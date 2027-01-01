import ExpCore
import ExpUI
import SwiftUI
import UIKit
#if canImport(ExponentialUI)
import ExponentialUI
import ExponentialUICore
internal import ExponentialUIPrimitives
#endif

/// #EXP-1674: the team of the chat holding a card, for its `~/` and `#IDENT`
/// links; nil = the account's first team.
private struct CardTeamIdKey: EnvironmentKey {
    static let defaultValue: String? = nil
}

/// #EXP-2079 (agent-settings.json `assistant.chatTeams`): the chat's teams a
/// card's `#IDENT` refs resolve in (an identifier found in several = the
/// first team's); empty = `cardTeamId` alone.
private struct CardTeamIdsKey: EnvironmentKey {
    static let defaultValue: [String] = []
}

extension EnvironmentValues {
    var cardTeamId: String? {
        get { self[CardTeamIdKey.self] }
        set { self[CardTeamIdKey.self] = newValue }
    }

    var cardTeamIds: [String] {
        get { self[CardTeamIdsKey.self] }
        set { self[CardTeamIdsKey.self] = newValue }
    }
}

extension View {
    /// #EXP-2079: a chat whose own team is not synced (the Assistant's
    /// conversation in its member's personal team) hands its cards the
    /// chat's teams: `~/` resolves against the first, `#IDENT` in them all.
    /// Any other chat keeps the defaults (the first team).
    func cardChatTeams(_ teamIds: [String], ownTeamSynced: Bool) -> some View {
        environment(\.cardTeamId, ownTeamSynced ? nil : teamIds.first)
            .environment(\.cardTeamIds, ownTeamSynced ? [] : teamIds)
    }
}

// EXP-1280 custom plan mode: THE rich plan / question card's form parts
// (fixtures/plan-card.json ×4: web `session-chat-view.tsx` + `ask-card.tsx`,
// desktop `chat_screen.rs`, Android `ChatParts.kt`). `ChatAskCard` hands
// them to `QuestionCard` (the AskCard header + the markdown body + the
// decision rows stay THE card): the inline surface, then one block per
// question = the prompt (strong), `chooseOne` / `chooseAny`, the options as
// THE option rows (text only) or as picture TILES (`GlassChoiceTiles`, the
// eUI `ChoiceTiles` primitive), and the `custom` answer field (#EXP-2550:
// typed in the card, `DecisionAnswerField`). Answered =
// closed: the picks highlighted, the rest inert. Every number comes from
// `PlanCard.Card` / `PlanCard.Tiles` (the ONE look ×4).

/// The person's in-progress answer to one rich card: the picked labels and
/// the typed `custom` text per question (a question card's own form uses the
/// key `""`), and the inline surface's live model.
@MainActor
@Observable
final class PlanCardDraft {
    var picks: [String: [String]] = [:]
    var custom: [String: String] = [:]
    /// The plan's feedback field (sent with any decision).
    var feedback = ""
    @ObservationIgnored let surface = PlanCardSurfaceHandle()

    /// No pick, no typed answer, no notes.
    var isEmpty: Bool {
        picks.values.allSatisfy(\.isEmpty)
            && (custom.values + [feedback]).allSatisfy { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    /// A tap on an option: a single choice picks it (the typed text yields),
    /// a multiple one toggles it — the picks kept in OPTION order (`order` =
    /// the card's labels; `PlanCard.togglePick`, web `togglePick`).
    func toggle(_ questionId: String, label: String, multi: Bool, order: [String]) {
        picks[questionId] = PlanCard.togglePick(picks[questionId] ?? [], label: label, multi: multi, order: order)
        if !multi { custom[questionId] = "" }
    }

    /// Typing the `custom` answer: capped at `PlanCard.labelMax` (the
    /// server's label limit); a single choice drops its pick.
    func type(_ questionId: String, text: String, multi: Bool) {
        custom[questionId] = String(text.prefix(PlanCard.labelMax))
        if !multi, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { picks[questionId] = [] }
    }

    /// The labels one question answers with (picks, then the typed text).
    func answer(_ questionId: String) -> [String] {
        var labels = picks[questionId] ?? []
        let typed = (custom[questionId] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if !typed.isEmpty { labels.append(typed) }
        return labels
    }

    /// A plan's answers by question id (unanswered questions left out).
    func planAnswers(_ questions: [ChatPlanQuestion]) -> [String: [String]] {
        var answers: [String: [String]] = [:]
        for question in questions {
            let labels = answer(question.id)
            if !labels.isEmpty { answers[question.id] = labels }
        }
        return answers
    }
}

/// One question block (a plan's question, or a question card's options):
/// `editable` = the card still waits on this reader; `picked` = the labels
/// shown picked (the draft's, or the stamped answers once closed). The
/// prompt `xs` semibold, the choose caption `2xs` muted `blockInnerGap`
/// under it, the options `optionsGap` under that, then THE `custom` answer
/// field (#EXP-2550: the card's draft text, typed in place).
struct PlanCardQuestionBlock: View {
    /// #EXP-2969: false = the answer is text only.
    var takesFiles = true
    let questionId: String
    /// nil = no prompt line (a question card's prompt is the card body).
    let prompt: String?
    /// The choose caption (a plan's question: always; a question card: only
    /// "Choose any" while a multi waits). nil = none.
    let caption: String?
    let multi: Bool
    let custom: Bool
    let options: [TreeQuestionOption]
    let picked: [String]
    let editable: Bool
    /// The draft's typed answer (the card's ONE draft, shared with the band).
    let customText: String
    /// The card's strip (the field's paperclip and paste stage there).
    let attachments: DecisionAttachments
    let onToggle: (String) -> Void
    let onType: (String) -> Void

    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        VStack(alignment: .leading, spacing: PlanCard.Card.optionsGap) {
            if (prompt?.isEmpty == false) || caption != nil {
                VStack(alignment: .leading, spacing: PlanCard.Card.blockInnerGap) {
                    if let prompt, !prompt.isEmpty {
                        Text(prompt)
                            .font(.expCaption.weight(.semibold))
                            .foregroundStyle(.ink)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let caption {
                        Text(caption)
                            .font(.expCaption2)
                            .foregroundStyle(.ink(TextOpacity.tertiary))
                    }
                }
            }
            switch PlanCard.optionRows(options) {
            case .list:
                VStack(alignment: .leading, spacing: PlanCard.Tiles.labelGap) {
                    ForEach(Array(options.enumerated()), id: \.offset) { index, option in
                        PlanCardOptionRow(
                            option: option,
                            picked: picked.contains(option.label),
                            multi: multi,
                            editable: editable
                        ) { onToggle(option.label) }
                        .accessibilityIdentifier("\(PlanCard.TestIds.option)-\(index + 1)")
                    }
                }
            case .tiles:
                GlassChoiceTiles(
                    options.enumerated().map { index, option in
                        GlassChoiceTile(
                            label: option.label,
                            description: option.description,
                            hasPicture: option.attachmentId != nil,
                            identifier: "\(PlanCard.TestIds.tile)-\(index + 1)"
                        )
                    },
                    selected: Set(options.indices.filter { picked.contains(options[$0].label) }),
                    multiple: multi,
                    enabled: editable,
                    columns: sizeClass == .compact ? PlanCard.Tiles.phoneColumns : PlanCard.Tiles.columns,
                    onToggle: { onToggle(options[$0].label) }
                ) { index in
                    if let attachmentId = options[index].attachmentId {
                        PlanCardPicture(attachmentId: attachmentId)
                    }
                }
            }
            if custom {
                customRow
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(PlanCard.TestIds.question)
    }

    /// `copy.custom` = THE answer field (#EXP-2550, decision-card.json
    /// INLINE ANSWER FIELD): a row that expands in place; closed, a typed
    /// answer (a pick that is no option) reads as a picked row.
    @ViewBuilder
    private var customRow: some View {
        if editable {
            DecisionAnswerField(
                attachments: attachments,
                takesFiles: takesFiles,
                key: DecisionAttachments.customKey(questionId),
                text: customText,
                placeholder: PlanCard.Copy.custom,
                write: onType
            )
        } else if let typed = picked.first(where: { label in !options.contains { $0.label == label } }) {
            PlanCardOptionRow(
                option: TreeQuestionOption(label: typed),
                picked: true,
                multi: multi,
                editable: false
            ) {}
            .accessibilityIdentifier(PlanCard.TestIds.custom)
        }
    }
}

/// N-12: THE sheet's pinned footer (plan-card.json `stepper`): `onBack` /
/// `onNext` as small secondary buttons (`buttonGap` apart; Back leads the
/// row, the rest right-aligned); the last page carries THE decision instead
/// of Next: the reject option as a small secondary button, the approve
/// option as the small primary button with a trailing chevron menu holding
/// the fresh option; approving is disabled while `approveIssue` names a
/// missing answer (the issue line under the row); picking the reject button
/// shows the feedback field above the row and the row reads Cancel + the
/// reject as the primary. `decision` nil = a plain pager.
struct PlanCardFooter: View {
    struct Decision {
        /// Why approving waits (`copy.answerIssues`), else nil.
        let approveIssue: String?
        /// The reject button was picked: the feedback field shows.
        @Binding var rejecting: Bool
        @Binding var feedback: String
        let onDecide: (AskDock.PlanOption) -> Void
        /// The answer is on its way (the buttons go inert).
        var busy = false
    }

    var onBack: (() -> Void)?
    var onNext: (() -> Void)?
    var decision: Decision?

    private static func option(_ key: String) -> AskDock.PlanOption? {
        AskDock.planOptions.first { $0.key == key }
    }

    var body: some View {
        VStack(alignment: .trailing, spacing: PlanCard.Stepper.buttonGap) {
            if let decision, decision.rejecting {
                PlanCardField(
                    placeholder: AskDock.Copy.feedbackPlaceholder,
                    text: decision.$feedback,
                    multiline: true,
                    identifier: PlanCard.TestIds.feedback
                )
            }
            // N-14: a row host — inside the Dock sheet the Yes menu's row
            // discloses under the whole button row.
            InlinePickerRow {
                HStack(spacing: PlanCard.Stepper.buttonGap) {
                    if let onBack {
                        PlanCardSecondaryButton(label: PlanCard.Copy.back, action: onBack)
                            .accessibilityIdentifier(PlanCard.TestIds.stepBack)
                    }
                    Spacer(minLength: 0)
                    if let onNext {
                        PlanCardSecondaryButton(label: PlanCard.Copy.next, action: onNext)
                            .accessibilityIdentifier(PlanCard.TestIds.stepNext)
                    } else if let decision, let reject = Self.option("reject"), let approve = Self.option("approve") {
                        if decision.rejecting {
                            PlanCardSecondaryButton(label: PlanCard.Copy.cancel) { decision.rejecting = false }
                            GlassPill(
                                reject.label, mode: .action { decision.onDecide(reject) }, primary: true,
                                enabled: !decision.busy
                            )
                            .accessibilityIdentifier("plan-card-decide")
                        } else {
                            PlanCardSecondaryButton(label: reject.label) { decision.rejecting = true }
                                .disabled(decision.busy)
                                .accessibilityIdentifier("plan-card-reject")
                            PlanCardApproveButton(
                                approve: approve,
                                fresh: Self.option("approve-fresh"),
                                enabled: decision.approveIssue == nil && !decision.busy,
                                onDecide: decision.onDecide
                            )
                        }
                    }
                }
            }
            if let decision, !decision.rejecting, let issue = decision.approveIssue {
                Text(issue)
                    .font(.expCaption2)
                    .foregroundStyle(DesignTokens.Semantic.yellow)
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .accessibilityIdentifier(PlanCard.TestIds.issue)
            }
        }
        .frame(maxWidth: .infinity)
    }
}

/// A footer's secondary button (web's `secondary` Button): the quiet solid, no
/// hairline.
private struct PlanCardSecondaryButton: View {
    let label: String
    let action: () -> Void

    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        Button(action: action) {
            Text(label)
                .font(.expCaption.weight(.medium))
                .foregroundStyle(DesignTokens.Palette.secondaryForeground)
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, GlassPillTokens.horizontalPaddingSm)
                .frame(height: GlassPillTokens.heightSm)
                .background(DesignTokens.Palette.secondary, in: Capsule())
                .contentShape(Capsule())
        }
        .buttonStyle(PressScaleButtonStyle(dims: true))
        .opacity(isEnabled ? 1 : 0.5)
    }
}

/// "Yes" and its chevron as ONE small primary button split by a hairline, whose
/// menu holds "Yes, and start with a fresh context" (web's split button).
private struct PlanCardApproveButton: View {
    let approve: AskDock.PlanOption
    let fresh: AskDock.PlanOption?
    let enabled: Bool
    let onDecide: (AskDock.PlanOption) -> Void

    /// N-6 + N-14: inside a sheet (THE Dock sheet) the menu's row discloses
    /// INLINE, under the footer row (`PlanCardFooter`'s `InlinePickerRow`).
    @Environment(\.pickerPresentation) private var hostPresentation

    var body: some View {
        HStack(spacing: 0) {
            Button { onDecide(approve) } label: {
                Text(approve.label)
                    .font(.expCaption.weight(.medium))
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, GlassPillTokens.horizontalPaddingSm)
                    .frame(height: GlassPillTokens.heightSm)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressScaleButtonStyle(dims: true))
            .accessibilityIdentifier(PlanCard.TestIds.decision)
            if let fresh {
                DesignTokens.Palette.primaryForeground.opacity(0.2)
                    .frame(width: GlassTokens.hairline, height: GlassPillTokens.heightSm)
                if hostPresentation == .inline {
                    GlassPicker(
                        items: [PickerItem(value: fresh.key, label: fresh.label)],
                        mode: .single,
                        value: [],
                        onChange: { _ in onDecide(fresh) },
                        disabled: !enabled
                    ) {
                        chevron
                    }
                    .accessibilityLabel(fresh.label)
                    .accessibilityIdentifier("plan-card-decide-fresh")
                } else {
                    GlassMenu {
                        GlassMenuItem(fresh.label) { onDecide(fresh) }
                    } label: {
                        chevron
                    }
                    .accessibilityLabel(fresh.label)
                    .accessibilityIdentifier("plan-card-decide-fresh")
                }
            }
        }
        .foregroundStyle(DesignTokens.Palette.primaryForeground)
        .background(DesignTokens.Palette.primary, in: Capsule())
        .clipShape(Capsule())
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.5)
    }

    private var chevron: some View {
        AppIcon(AppIcons.uiChevronDown, size: 12)
            .foregroundStyle(DesignTokens.Palette.primaryForeground)
            .frame(width: 26, height: GlassPillTokens.heightSm)
            .contentShape(Rectangle())
    }
}

/// THE card's plain field (plan-card.json): the `custom` answer (single
/// line, `rowMinHeight`) and the plan's feedback (multi-line,
/// `fieldMinHeight`), `xs` type.
struct PlanCardField: View {
    let placeholder: String
    @Binding var text: String
    let multiline: Bool
    let identifier: String

    var body: some View {
        GlassTextField(
            placeholder,
            text: $text,
            lines: multiline ? 1...5 : nil,
            verticalPadding: PlanCard.Card.optionsGap,
            minHeight: multiline ? PlanCard.Card.fieldMinHeight : PlanCard.Card.rowMinHeight,
            accessibilityIdentifier: identifier
        )
        .font(.expCaption)
    }
}

/// THE option row of the rich card. Open: the label over its description in
/// a glass row, a single choice's pick = a TRAILING check, a multiple
/// choice's = the LEADING square checkbox (`ExpCheckbox`). Closed: no
/// fill, a leading emerald check on the picks, the rest muted at
/// `inertOpacity`.
struct PlanCardOptionRow: View {
    let option: TreeQuestionOption
    let picked: Bool
    let multi: Bool
    let editable: Bool
    let onTap: () -> Void

    private static let glyph: CGFloat = 14

    var body: some View {
        if editable {
            Button(action: onTap) { openRow }
                .buttonStyle(.plain)
                .accessibilityAddTraits(picked ? [.isSelected] : [])
        } else {
            closedRow
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(picked ? [.isSelected] : [])
        }
    }

    private var openRow: some View {
        let shape = RoundedRectangle(cornerRadius: PlanCard.Card.rowRadius)
        return HStack(alignment: .center, spacing: 6) {
            if multi {
                ExpCheckbox(checked: picked)
            }
            VStack(alignment: .leading, spacing: PlanCard.Card.blockInnerGap) {
                Text(option.label)
                    .font(.expCaption.weight(.medium))
                    .foregroundStyle(.ink)
                    .multilineTextAlignment(.leading)
                if let description = option.description, !description.isEmpty {
                    Text(description)
                        .font(.expCaption2)
                        .foregroundStyle(.ink(TextOpacity.tertiary))
                        .multilineTextAlignment(.leading)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if picked, !multi {
                AppIcon(AppIcons.uiCheck, size: Self.glyph)
                    .foregroundStyle(.ink)
            }
        }
        .padding(.horizontal, PlanCard.Card.blockGap)
        .padding(.vertical, PlanCard.Card.optionsGap)
        .frame(minHeight: PlanCard.Card.rowMinHeight)
        .contentShape(Rectangle())
        .background(picked ? GlassTokens.fillActive : GlassTokens.fillRow, in: shape)
        .overlay(
            shape.stroke(picked ? GlassTokens.strokeActive : GlassTokens.strokeCard, lineWidth: GlassTokens.hairline)
        )
    }

    private var closedShape: RoundedRectangle { RoundedRectangle(cornerRadius: PlanCard.Card.rowRadius) }

    private var closedRow: some View {
        HStack(alignment: .center, spacing: 6) {
            ZStack {
                if picked {
                    AppIcon(AppIcons.uiCheck, size: Self.glyph)
                        .foregroundStyle(DesignTokens.Semantic.green)
                }
            }
            .frame(width: Self.glyph, height: Self.glyph)
            Text(option.label)
                .font(.expCaption)
                .foregroundStyle(.ink(picked ? TextOpacity.primary : PlanCard.Card.inertOpacity))
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, PlanCard.Card.blockGap)
        .padding(.vertical, PlanCard.Card.optionsGap)
        .frame(minHeight: PlanCard.Card.rowMinHeight)
        // The picks keep the open row's picked fill + stroke; the rest none.
        .background(picked ? GlassTokens.fillActive : Color.clear, in: closedShape)
        .overlay(closedShape.stroke(picked ? GlassTokens.strokeActive : Color.clear, lineWidth: GlassTokens.hairline))
    }
}

/// An option's picture through the instance (the attachment loader the
/// markdown images and result tiles share), aspect-filled into its tile.
struct PlanCardPicture: View {
    let attachmentId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @State private var image: UIImage?

    var body: some View {
        ZStack {
            if let image {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFill()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .clipped()
        .accessibilityHidden(true)
        .task(id: attachmentId) {
            let loader = AttachmentImageLoader(
                baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
                accountId: accountId,
                httpClient: deps.httpClient,
                pendingImages: [:]
            )
            image = try? await loader.load("/api/attachments/\(attachmentId)")
        }
    }
}

// MARK: - The inline surface

/// The card's hold on its inline surface: the live renderer model (when the
/// app links the Exponential UI painter) whose data model is snapshotted into
/// `surfaceData` when the person answers.
@MainActor
final class PlanCardSurfaceHandle {
    #if canImport(ExponentialUI)
    var model: SurfaceModel?
    #endif

    /// The surface's data model now (nil = no live surface).
    func snapshot() -> CardJSON? {
        #if canImport(ExponentialUI)
        guard let model,
              let data = model.data.json.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]),
              let value = CardJSON(any: object),
              value.objectValue != nil
        else { return nil }
        return value
        #else
        return nil
        #endif
    }
}

/// The agent-authored Exponential UI core surface, full card width in its own
/// frame (`plan-card-surface`): the real renderer with a card host (no
/// transport: actions and inputs reach nobody, host functions are no-ops, so
/// only the core's `set` runs; links open NOTHING — a tap on a `Link` or a
/// markdown link in an agent-authored surface must never leave the app;
/// media = `/api/attachments/*` through the instance with the account's auth,
/// else https). Without the painter linked: the frame reading `copy.surface`.
struct PlanCardSurfaceView: View {
    let surface: CardSurface
    let handle: PlanCardSurfaceHandle
    /// Answered = closed: the surface paints its data but takes no input.
    let editable: Bool
    /// An answered card's stored `surfaceData` (the data model as the person
    /// answered it), applied OVER `surface.data` (web `PlanCardSurface`'s
    /// `data`). nil = the agent's initial values.
    var data: CardJSON? = nil
    /// Session 58cb32df (chats.json SURFACE CARD): the inline preview
    /// answers nothing — a press whose action event is `replyEvent` with a
    /// non-empty `context.text` hands that text out (`Chats.surfaceReply`);
    /// nil = actions reach nobody (the plan / question card).
    var onReply: ((String) -> Void)? = nil
    /// #EXP-2067 (chat-express.json ACTIONS): every action event (an
    /// exponential_show card's `surfaceAction`); set, it wins over `onReply`.
    var onAction: ((ChatExpress.ActionEvent) -> Void)? = nil
    /// The surface card draws its own frame (no `copy.surface` label).
    var bare = false
    /// The `copy.surface` caption above the frame (#NEW-146: an
    /// elicitation's form has none: it IS the question).
    var caption = true
    /// #NEW-146: every change of the data model (an elicitation's Submit
    /// waits for its required fields).
    var onData: ((CardJSON?) -> Void)? = nil
    /// chats.json `surfaceCard.enter.children`: a LIVE arrival staggers the
    /// root's first-level children in (never under reduce motion).
    var staggerChildren = false
    /// #EXP-2331 (plan-card.json `designSystem`): the card's pinned version
    /// the surface paints with (nil = the default theme).
    var designSystem: CardDesignSystem? = nil

    var body: some View {
        // The `copy.surface` label ABOVE its frame (web `PlanCardSurface`).
        if !surface.readable {
            // plan-card.json `surfaceReadableCases`: not A2UI 1.0.
            TranscriptMarkerRow(label: ChatExpress.Copy.blockFailed)
        } else if bare {
            content
                .frame(maxWidth: .infinity, alignment: .leading)
        } else {
        VStack(alignment: .leading, spacing: PlanCard.Card.surfaceLabelGap) {
            if caption {
                Text(PlanCard.surfaceCaption(designSystem))
                    .font(.expCaption2.weight(.medium))
                    .foregroundStyle(.ink(TextOpacity.tertiary))
            }
            // #EXP-2440 (one card level): the surface sits IN its card,
            // no frame of its own (web `PlanCardSurface`).
            content
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(PlanCard.TestIds.surface)
        }
    }

    @ViewBuilder
    private var content: some View {
        #if canImport(ExponentialUI)
        PlanCardLiveSurface(
            surface: surface, data: data, handle: handle, onReply: onReply, onAction: onAction,
            staggerChildren: staggerChildren, onData: onData, designSystem: designSystem
        )
            .allowsHitTesting(editable || onReply != nil || onAction != nil)
        #else
        // Without the painter linked: a quiet placeholder band.
        if bare {
            Text(PlanCard.Copy.surface)
                .font(.expFootnote)
                .foregroundStyle(.ink(TextOpacity.tertiary))
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        }
        #endif
    }
}

#if canImport(ExponentialUI)
/// The live renderer: one `SurfaceModel` per card, fed the NestedNode root and
/// the initial data model once (`surface.data`, then the stamped `data`).
private struct PlanCardLiveSurface: View {
    let surface: CardSurface
    let data: CardJSON?
    let handle: PlanCardSurfaceHandle
    var onReply: ((String) -> Void)? = nil
    var onAction: ((ChatExpress.ActionEvent) -> Void)? = nil
    var staggerChildren = false
    var onData: ((CardJSON?) -> Void)? = nil
    var designSystem: CardDesignSystem? = nil

    @Environment(\.motion) private var motion
    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.cardTeamId) private var cardTeamId
    @Environment(\.cardTeamIds) private var cardTeamIds
    @State private var model: SurfaceModel?
    @State private var failed = false
    /// The `buildKey` the current model was built from: a re-appearing card
    /// (a pager page coming back) keeps its model instead of rebuilding it.
    @State private var builtKey: String?

    /// #EXP-2331: the pinned version's theme (loading = THE skeleton).
    private var pinned: CardDesignSystemThemes.State {
        CardDesignSystemThemes.shared.state(designSystem, accountId: accountId)
    }

    /// Rebuild when the root, the stamped data (a card closing brings the
    /// person's values with it) or the pinned theme changes.
    private var buildKey: String {
        let theme: String = switch pinned {
        case .loading: "loading"
        case let .ready(theme): (theme?.theme?.compactString ?? "") + "\u{0}" + (theme?.density ?? "")
        }
        return surface.rootJSON + "\u{0}" + (data?.compactString ?? "") + "\u{0}" + theme
    }

    var body: some View {
        Group {
            if pinned == .loading {
                // feedback-states.json: THE skeleton at the surface's width.
                SkeletonRows(rows: 3, rowHeight: 32, dot: false, dividers: false)
                    .frame(maxWidth: .infinity)
                    .task {
                        CardDesignSystemThemes.shared.load(designSystem, accountId: accountId, api: deps.designSystemsApi)
                    }
            } else if let model {
                AppSurface(model: model)
                    .overlay(alignment: .topLeading) {
                        if staggerChildren, !motion.reduceMotion { childVeils(model) }
                    }
                    // A rebuilt model = a fresh painter: the surface feeds its
                    // width from a geometry CHANGE, so a new model under the
                    // same view (an unchanged width) would never lay out and
                    // paint an empty bar (a question card).
                    .id(ObjectIdentifier(model))
                    // Every input runs a pass: the data model as it stands.
                    .onChange(of: model.passCount, initial: true) { onData?(handle.snapshot()) }
            } else if failed {
                EmptyView()
            } else {
                Color.clear.frame(height: 1)
            }
        }
        .task(id: buildKey) { build() }
    }

    /// Each first-level child of the root veiled in the card's own fill
    /// until its turn (Android `SurfaceCard`'s veil): the stagger without
    /// reaching into the renderer.
    @ViewBuilder
    private func childVeils(_ model: SurfaceModel) -> some View {
        if let root = model.rootIndex, let info = model.node(root) {
            let origin = model.frame(root).origin
            ZStack(alignment: .topLeading) {
                ForEach(Array(info.children.enumerated()), id: \.element) { index, child in
                    let rect = model.frame(child)
                    SurfaceChildVeil(
                        rect: rect.offsetBy(dx: -origin.x, dy: -origin.y),
                        index: index
                    )
                }
            }
            .allowsHitTesting(false)
        }
    }

    private func build() {
        guard case let .ready(themed) = pinned else { return }
        guard model == nil || builtKey != buildKey else { return }
        builtKey = buildKey
        let host = PlanCardSurfaceHost(
            baseURL: deps.auth.instanceBaseURL(forAccountId: accountId),
            accountId: accountId,
            teamId: cardTeamId,
            teamIds: cardTeamIds,
            deps: deps,
            httpClient: deps.httpClient
        )
        host.onReply = onReply
        if let onAction { host.onEvent = { event, _ in onAction(event) } }
        do {
            let next = try SurfaceModel(
                id: "plan-card-\(abs(surface.rootJSON.hashValue))",
                // #EXP-2331: the pinned version's stamped theme + density.
                options: themed.map {
                    SurfaceOptions(
                        theme: DesignSystemSurface.handle($0.theme) ?? ThemeHandle.builtin("exponential"),
                        mode: .app,
                        settings: SurfaceSettings(
                            mode: AppearanceStore.shared.isLight ? .light : .dark, density: SurfaceSettings.Density(rawValue: $0.density) ?? .default
                        )
                    )
                } ?? SurfaceOptions(theme: ThemeHandle.builtin("exponential"), mode: .app),
                host: host
            )
            try next.setNested(json: surface.rootJSON)
            // The agent's initial values, then the person's stamped ones over
            // them (web: `{ ...surface.data, ...data }`).
            let initial = surface.data?.objectValue ?? [:]
            let stamped = data?.objectValue ?? [:]
            for (key, value) in initial.merging(stamped, uniquingKeysWith: { _, person in person }) {
                let pointer = "/" + key.replacingOccurrences(of: "~", with: "~0").replacingOccurrences(of: "/", with: "~1")
                next.setData(path: pointer, value: JSONValue.parse(value.compactString))
            }
            model = next
            handle.model = next
        } catch {
            failed = true
        }
    }
}

/// One child's veil: the card fill over its frame, fading out after
/// `startAfterMs + index · staggerMs` (`surfaceCard.enter.children`).
private struct SurfaceChildVeil: View {
    let rect: CGRect
    let index: Int

    @Environment(\.motion) private var motion
    @State private var gone = false

    var body: some View {
        let rise = gone ? 0 : CGFloat(Chats.SurfaceEnter.Children.fromTranslateY)
        Rectangle()
            .fill(GlassTokens.opaqueCardFill)
            .frame(width: max(rect.width, 0), height: max(rect.height + rise, 0))
            .offset(x: rect.minX, y: rect.minY - rise)
            .opacity(gone ? 0 : 1)
            .onAppear {
                guard !gone else { return }
                withAnimation(
                    motion.decelerate(DesignTokens.Motion.Duration.standard)?
                        .delay(Chats.SurfaceEnter.childDelayMs(index) / 1000)
                ) { gone = true }
            }
    }
}

/// The card's host plugin: no transport, no host functions; media resolves
/// against the instance, attachments load with the account's auth. #EXP-1674
/// (plan-card.json): links = in-app and https through THE opener, with the
/// card's team for `~/`; a Row subtitle's `#IDENT` refs that resolve are links.
@MainActor
final class PlanCardSurfaceHost: HostPlugin {
    let baseURL: URL?
    let accountId: String
    let teamId: String?
    /// #EXP-2079: the chat's teams the `#IDENT` refs resolve in; empty =
    /// `teamId` alone.
    let teamIds: [String]
    let deps: AppDependencies
    let httpClient: HTTPClient

    init(
        baseURL: URL?, accountId: String, teamId: String?, teamIds: [String] = [], deps: AppDependencies,
        httpClient: HTTPClient
    ) {
        self.baseURL = baseURL
        self.accountId = accountId
        self.teamId = teamId
        self.teamIds = teamIds
        self.deps = deps
        self.httpClient = httpClient
    }

    /// Never the protocol's default: that would hand a universal link to
    /// `UIApplication.open`, and any https to the system.
    func openUrl(_ url: String) {
        LinkOpener.openCardLink(url, origin: base ?? "", accountId: accountId, teamId: teamId, deps: deps)
    }

    func textLinks(_ text: String) -> [TextLinkSegment]? {
        LinkOpener.issueTextLinks(text, accountId: accountId, teamId: teamId, teamIds: teamIds, deps: deps)
    }

    /// The surface card's reply hook (`Chats.surfaceReply`).
    var onReply: ((String) -> Void)?
    /// #EXP-2067 (chat-express.json ACTIONS): EVERY action event, whole (an
    /// Express block's surface, an exponential_show card); set, it wins.
    var onEvent: ((ChatExpress.ActionEvent, _ surfaceId: String) -> Void)?

    func onAction(_ event: SurfaceActionEvent) {
        if let onEvent {
            onEvent(ExpressActions.event(event), event.surfaceId)
            return
        }
        guard let onReply else { return }
        var context: [String: Any]?
        if case let .object(fields) = event.context {
            switch fields["text"] {
            case let .string(text)?: context = ["text": text]
            case .some: context = ["text": 0]
            case nil: context = [:]
            }
        }
        if let text = Chats.surfaceReply(name: event.name, context: context) {
            onReply(text)
        }
    }

    private var base: String? {
        baseURL.map { $0.absoluteString.hasSuffix("/") ? String($0.absoluteString.dropLast()) : $0.absoluteString }
    }

    /// VAPP-107: private, loopback and link-local hosts are denied by
    /// default; a self-hosted LAN instance opts EXACTLY its own API host back
    /// in (never the whole LAN; web `ownPrivateHosts`). A public host listed
    /// here changes nothing.
    var ownPrivateHosts: [String]? {
        baseURL?.host().map { [$0] }
    }

    var mediaOptions: MediaOptions? {
        // https everywhere; the instance's own scheme (a LAN self-host may be
        // plain http) only for its attachments.
        MediaOptions(
            baseUrl: base,
            schemes: ["https"] + (baseURL?.scheme == "http" ? ["http"] : []) + [SealedPictures.scheme],
            allowPrivate: ownPrivateHosts
        )
    }

    /// #EXP-1674: `~/x` = the card's team. #PERF-5: read each time, never
    /// lazily held: the slug is a memo peek, nil until it has loaded.
    private var linkBase: String? { LinkOpener.linkBase(teamId: teamId, accountId: accountId, deps: deps) }

    // https, plus the instance's own scheme (a LAN self-host may be plain http).
    var urlPolicy: UrlPolicy? {
        UrlPolicy(schemes: ["https"] + (baseURL?.scheme == "http" ? ["http"] : []), allowPrivate: ownPrivateHosts, baseUrl: base, linkBase: linkBase)
    }

    /// #EXP-1949 (image-actions.json `imageSource`): another website's
    /// picture is a link, never fetched; any other refused source its alt.
    func imageSource(_ src: String, alt: String) -> ImageSource? {
        ImageSource(ImageActions.imageSource(src, alt: alt, origin: base ?? ""))
    }

    /// #EXP-1949: Copy image + Share on every rendered picture.
    var hasImageMenu: Bool { true }

    func imageMenu(_ target: ImageTarget, onTap: (() -> Void)?, content: AnyView) -> AnyView {
        let sealed = SealedFileRef.of(target.src, baseURL: baseURL) != nil
        return AnyView(content.imageActionsMenu(onTap: onTap, original: { ImageOriginal(data: try await target.bytes(), sealed: sealed) }))
    }

    func mediaRequest(_ src: String) -> URLRequest? {
        guard let base else { return nil }
        // #EXP-2969: an encrypted picture comes from `appFile`.
        if SealedFileRef.of(src, baseURL: baseURL) != nil {
            return SealedPictures.request(src, baseURL: baseURL, accountId: accountId)
        }
        let attachments = "\(base)/api/attachments/"
        if src.hasPrefix("/api/attachments/") || src.hasPrefix(attachments) {
            let absolute = src.hasPrefix("/") ? base + src : src
            guard let url = URL(string: absolute) else { return nil }
            return httpClient.request(url, accountId: accountId, contentType: nil)
        }
        // Anything else: an absolute https url through the media policy.
        guard src.lowercased().hasPrefix("https://") else { return nil }
        return policyMediaRequest(src, options: MediaOptions(schemes: ["https"]))
    }

    var appFile: AppFileLoader? { SealedPictures.loader(accountId: accountId) }
}
#endif
