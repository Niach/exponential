import ExpCore
import ExpUI
import GRDB
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// #EXP-2488: the transcript's row views (moved out of AgentSessionView.swift).

/// EXP-787 — the transcript's own type scale, straight off the shared tokens:
/// prose at `bodySize` on a `bodyLineHeight` line, every tool row and caption
/// at `toolSize`/`toolLineHeight`.
///
/// Those numbers are the DEFAULT-size values, not fixed points: each one goes
/// through `UIFontMetrics` for the text style it stands in for (prose `.body`,
/// tool rows `.caption1`), so the transcript keeps Dynamic Type exactly as the
/// `.subheadline`/`.caption` semantics it replaced did. `lineSpacing` is
/// LEADING and SwiftUI has no line-height modifier, so it is the difference
/// between the SCALED line box and the SCALED font — resolved per render,
/// never precomputed. (#VAPP-258: the read-only Markdown takes the theme's
/// `Markdown/*` chat rhythm instead.)
enum TranscriptType {
    static func bodyFont() -> Font { Font(bodyUIFont()) }

    static func bodyLineSpacing() -> CGFloat {
        leading(
            lineHeight: DesignTokens.Transcript.bodyLineHeight,
            font: bodyUIFont(),
            textStyle: .body
        )
    }

    static func toolFont(_ weight: PlatformFont.Weight = .regular) -> Font {
        Font(toolUIFont(weight))
    }

    static func toolLineSpacing() -> CGFloat {
        leading(
            lineHeight: DesignTokens.Transcript.toolLineHeight,
            font: toolUIFont(.regular),
            textStyle: .caption1
        )
    }

    private static func bodyUIFont() -> PlatformFont {
        scaled(size: DesignTokens.Transcript.bodySize, weight: .regular, textStyle: .body)
    }

    private static func toolUIFont(_ weight: PlatformFont.Weight) -> PlatformFont {
        scaled(size: DesignTokens.Transcript.toolSize, weight: weight, textStyle: .caption1)
    }

    private static func scaled(
        size: CGFloat, weight: PlatformFont.Weight, textStyle: PlatformFont.TextStyle
    ) -> PlatformFont {
        UIFontMetrics(forTextStyle: textStyle)
            .scaledFont(for: .inter(size: size, weight: weight))
    }

    private static func leading(
        lineHeight: CGFloat, font: PlatformFont, textStyle: PlatformFont.TextStyle
    ) -> CGFloat {
        max(0, UIFontMetrics(forTextStyle: textStyle).scaledValue(for: lineHeight) - font.lineHeight)
    }
}

/// A tool row / transcript caption: 12pt on an 18pt line at the default text
/// size, scaled from there.
struct TranscriptToolText: ViewModifier {
    let weight: PlatformFont.Weight
    /// `UIFontMetrics` resolves off the CURRENT trait collection, which SwiftUI
    /// cannot see into — reading the size category is what makes this view
    /// re-evaluate (and re-bake the font) when the reader changes it.
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    func body(content: Content) -> some View {
        let _ = dynamicTypeSize
        content
            .font(TranscriptType.toolFont(weight))
            .lineSpacing(TranscriptType.toolLineSpacing())
    }
}

extension View {
    func transcriptToolText(_ weight: PlatformFont.Weight = .regular) -> some View {
        modifier(TranscriptToolText(weight: weight))
    }
}

/// Assistant prose — a small glyph + a full-width selectable markdown render
/// (EXP-440: claude narrates in markdown, so lists, code and images have to
/// come out as themselves). EXP-274 dropped the glass speech bubble: agent
/// output is the feed's bulk, and the bubble insets cost real width on a phone.
/// EXP-783 / #EXP-1380: THE transcript's `Load earlier` ghost button — the
/// run view's, and every chat's window (chats.json WINDOW ×4).
struct TranscriptLoadEarlierButton: View {
    let action: () -> Void

    var body: some View {
        Button(Chats.Copy.loadEarlier, action: action)
            .font(.expFootnote)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity)
            .padding(.bottom, 4)
            .accessibilityIdentifier(Chats.TestIds.loadEarlier)
    }
}

struct NarrationBubble: View {
    let text: String
    let context: AgentMarkdownContext
    /// #VAPP-258: the reply still being written (`streaming: true`).
    var streaming = false

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            AppIcon(AppIcons.codingAssistant, size: 11)
                .foregroundStyle(.ink(TextOpacity.tertiary))
                .padding(.top, 4)
            // EXP-440: narration is markdown (lists, code, images), rendered
            // through the block stack. Bare URLs stay tappable — the remote
            // `/login` flow publishes the claude sign-in URL as narration
            // (EXP-430) — now via cmark's GFM autolink rather than the hand
            // tokenizer this replaced.
            let shown = SealedFileText.splitRefused(text)
            VStack(alignment: .leading, spacing: 4) {
                if !shown.text.isEmpty || !shown.refused {
                    AgentMarkdownText(
                        text: shown.text,
                        context: context,
                        streaming: streaming
                    )
                }
                if shown.refused { SealedFilesRefusedLine() }
            }
        }
    }
}

/// A human turn (EXP-78): the initial prompt or a steered message — the
/// viewer's own side of THE message bubble (#EXP-1736 `MessageBubble`
/// `.own`: right; #FEED-239 the whole column left of the viewer's avatar),
/// always whole (#EXP-1888: a bubble never folds).
struct UserMessageBubble: View {
    let text: String
    let context: AgentMarkdownContext
    /// EXP-1553 (chats.json TRANSCRIPT ×4): the bubble's caption (`HH:mm`)
    /// INSIDE it bottom-right; nil = none.
    var caption: String?
    /// #FEED-237 (message-delivery.json): the delivery mark after the time
    /// (the viewer's own bubbles); nil = none.
    var status: MessageDelivery.State? = nil
    /// The bubble's menu (`bubbleActions`; long-press, a failed mark's
    /// press); empty = none.
    var actions: [MessageDelivery.Action] = []
    var onAction: (MessageDelivery.Action) -> Void = { _ in }
    /// #EXP-1876: the group's first bubble wears THE tail (`RowLayout.tail`).
    var tail: Bool = false

    /// EXP-698: a steered message with images (EXP-511) splits into its PROSE
    /// — whose `[Image #N]` markers become chips — and the embeds themselves,
    /// which stay below it. A message without embeds is the wire message and
    /// keeps the full markdown block render, markers and all: a marker with no
    /// picture behind it is prose, and chipping it would promise a preview
    /// that does not exist (web's `MarkerText` `count` gate).
    var body: some View {
        // #EXP-2969: files that don't open say so in one small line below.
        let (text, refused) = SealedFileText.splitRefused(text)
        let parsed = SteerImageMessage.parse(text)
        // Wave D: trailing file lines split off exactly like the embeds.
        let hasImages = !parsed.attachmentIds.isEmpty || !parsed.files.isEmpty
        let hasCaption = (caption?.isEmpty == false) || status != nil
        return MessageBubble(side: .own, hasFooter: hasCaption, tail: tail) {
            VStack(alignment: .leading, spacing: 4) {
                Group {
                    if text.isEmpty, refused {
                        EmptyView()
                    } else if !hasImages {
                        AgentMarkdownText(
                            text: text,
                            context: context,
                            hugsWidth: true
                        )
                    } else if !parsed.text.isEmpty {
                        if parsed.markers.isEmpty {
                            AgentMarkdownText(
                                text: parsed.text,
                                context: context,
                                hugsWidth: true
                            )
                        } else {
                            MarkedUpUserText(
                                text: parsed.text,
                                imageCount: parsed.attachmentIds.count
                            )
                        }
                    }
                }
                if !parsed.attachmentIds.isEmpty {
                    AgentMarkdownText(
                        text: SteerImageMessage.build(
                            text: "", attachmentIds: parsed.attachmentIds
                        ),
                        context: context,
                        hugsWidth: true
                    )
                    .padding(.top, parsed.text.isEmpty ? 0 : 4)
                }
                // Wave D: each file line = the comment's file row
                // (glyph + name, opens the attachment), never a broken image.
                if !parsed.files.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(Array(parsed.files.enumerated()), id: \.offset) { _, file in
                            SteerFileLinkRow(file: file)
                        }
                    }
                    .padding(.top, parsed.text.isEmpty && parsed.attachmentIds.isEmpty ? 0 : 4)
                }
                if refused { SealedFilesRefusedLine() }
            }
        } footer: {
            BubbleCaptionLine(caption: caption, status: status, actions: actions, onAction: onAction)
        }
        .modifier(MessageBubbleContextMenu(actions: actions, onAction: onAction))
    }
}

/// The long-press menu, only on a bubble that has one.
private struct MessageBubbleContextMenu: ViewModifier {
    let actions: [MessageDelivery.Action]
    let onAction: (MessageDelivery.Action) -> Void

    /// #EXP-1949 (`pressMenu`): a press on a rendered picture opens ITS menu
    /// (Copy image, Share), never this one.
    @State private var claim = ImagePressClaim()

    func body(content: Content) -> some View {
        if actions.isEmpty {
            content
        } else {
            content
                .environment(\.imagePressClaim, claim)
                .contextMenu {
                    if !claim.active {
                        MessageBubbleMenu(actions: actions, onAction: onAction)
                    }
                }
        }
    }
}

/// #FEED-237: the own bubble's menu (message-delivery.json `copy.menu`).
private struct MessageBubbleMenu: View {
    let actions: [MessageDelivery.Action]
    let onAction: (MessageDelivery.Action) -> Void

    var body: some View {
        ForEach(actions, id: \.self) { action in
            Button(role: action == .delete ? .destructive : nil) {
                onAction(action)
            } label: {
                Text(MessageDelivery.Copy.menu(action))
            }
            .accessibilityIdentifier("\(MessageDelivery.TestIds.menu)-\(action.rawValue)")
        }
    }
}

/// The caption line itself: the muted time, then the delivery mark (a
/// failed one is a press target opening the bubble's menu).
private struct BubbleCaptionLine: View {
    let caption: String?
    var status: MessageDelivery.State?
    var actions: [MessageDelivery.Action] = []
    var onAction: (MessageDelivery.Action) -> Void = { _ in }

    var body: some View {
        HStack(spacing: 4) {
            if let caption, !caption.isEmpty {
                Text(caption)
                    .font(.expCaption2)
                    .monospacedDigit()
                    .foregroundStyle(.ink(TextOpacity.tertiary))
                    .accessibilityIdentifier("user-message-caption")
            }
            if let status {
                if status == .failed, !actions.isEmpty {
                    Menu {
                        MessageBubbleMenu(actions: actions, onAction: onAction)
                    } label: {
                        MessageStatusMark(status)
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier(MessageDelivery.TestIds.menu)
                } else {
                    MessageStatusMark(status)
                }
            }
        }
    }
}

/// EXP-698: the PROSE of a steered message that carries `[Image #N]` markers.
/// The words flow as plain runs and a marker becomes a readonly `GlassPill`
/// beside them, so "crop [Image #2] tighter" reads as a sentence with a chip
/// in it. Markdown is deliberately NOT re-parsed here — a message that names
/// its pictures came from the composer as chat prose, and a block stack could
/// not flow around an inline chip anyway — but the two things the plain path
/// would otherwise lose are kept: line breaks (one flow row per line) and
/// bare URLs (rendered as `Link`, what cmark's autolink does on the markdown
/// path). The embeds are the caller's; this view renders text only.
private struct MarkedUpUserText: View {
    let text: String
    /// How many images the message actually carries. A marker outside
    /// `1...imageCount` — hand-typed, or left behind by an edit — is prose,
    /// not a chip: chipping it would promise a picture that is not there.
    let imageCount: Int
    /// EXP-787: this row bakes its own `UIFont` off `UIFontMetrics`, so it has
    /// to re-evaluate when the reader's text size changes.
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    /// One flowed item. Words are split out so the flow layout can wrap
    /// between them — a whole paragraph as one subview would simply overflow
    /// the bubble.
    private enum Piece: Identifiable {
        /// `text` is the word; when `url` is set only `text` is the anchor and
        /// `suffix` is the prose punctuation that followed it inside the same
        /// whitespace-delimited word (`https://x.dev).` → anchor + `).`).
        case word(id: Int, text: String, url: URL?, suffix: String)
        case marker(id: Int, index: Int)

        var id: Int {
            switch self {
            case .word(let id, _, _, _), .marker(let id, _): return id
            }
        }
    }

    /// A source line's pieces. Splitting on `\n` FIRST is what keeps a
    /// multi-line steer multi-line — one flow row per line, instead of every
    /// word of the message poured into a single wrapping paragraph.
    private struct Line: Identifiable {
        let id: Int
        let pieces: [Piece]
    }

    private var lines: [Line] {
        var lines: [Line] = []
        var current: [Piece] = []
        var nextId = 0

        func take() -> Int {
            defer { nextId += 1 }
            return nextId
        }
        func breakLine() {
            lines.append(Line(id: lines.count, pieces: current))
            current = []
        }

        for segment in SteerImageMessage.segments(of: text) {
            switch segment {
            case .text(let run):
                let runLines = run.components(separatedBy: "\n")
                for (offset, runLine) in runLines.enumerated() {
                    if offset > 0 { breakLine() }
                    for word in runLine.split(whereSeparator: \.isWhitespace) {
                        let word = String(word)
                        let anchor = Self.link(in: word)
                        current.append(.word(
                            id: take(),
                            text: anchor?.text ?? word,
                            url: anchor?.url,
                            suffix: anchor?.suffix ?? ""
                        ))
                    }
                }
            case .marker(let index):
                if index >= 1 && index <= imageCount {
                    current.append(.marker(id: take(), index: index))
                } else {
                    // Out of range: prose, exactly as the wire carried it.
                    current.append(.word(
                        id: take(),
                        text: SteerImageMessage.imageMarker(index),
                        url: nil,
                        suffix: ""
                    ))
                }
            }
        }
        breakLine()
        return lines
    }

    var body: some View {
        let _ = dynamicTypeSize
        // EXP-787: the flow rows ARE the message's lines, so their spacing is
        // the transcript's leading — a `lineSpacing` on the per-word `Text`s
        // could never reach them.
        VStack(alignment: .leading, spacing: TranscriptType.bodyLineSpacing()) {
            ForEach(lines) { line in
                if line.pieces.isEmpty {
                    // A blank line keeps its height — the paragraph break the
                    // sender typed is part of the message.
                    Text(verbatim: " ")
                        .font(TranscriptType.bodyFont())
                        .foregroundStyle(.clear)
                } else {
                    FlowLayout(spacing: 4) {
                        ForEach(line.pieces) { piece in
                            switch piece {
                            case .word(_, let word, let url, let suffix):
                                if let url {
                                    // One subview, no flow spacing inside it:
                                    // the punctuation belongs against the
                                    // anchor, not a space away from it.
                                    HStack(spacing: 0) {
                                        Link(destination: url) {
                                            Text(word)
                                                .font(TranscriptType.bodyFont())
                                                .underline()
                                                .foregroundStyle(Color(MarkdownStyle.linkColor))
                                        }
                                        if !suffix.isEmpty {
                                            Text(suffix)
                                                .font(TranscriptType.bodyFont())
                                                .foregroundStyle(.ink(0.9))
                                        }
                                    }
                                } else {
                                    Text(word)
                                        .font(TranscriptType.bodyFont())
                                        .foregroundStyle(.ink(0.9))
                                }
                            case .marker(_, let index):
                                GlassPill("Image \(index)", icon: AppIcons.editorImage)
                            }
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// A bare `http(s)://` word, with prose punctuation trimmed off the end —
    /// `(see https://x.dev).` must not link the `).`. Balanced closing
    /// brackets are kept, so `https://x.dev/a(b)` stays whole. Hand-mirrored
    /// from web's `lib/linkify.ts`, scoped to one whitespace-delimited word
    /// because that is all this flow layout ever hands it.
    private static func link(in word: String) -> (text: String, url: URL, suffix: String)? {
        let lowered = word.lowercased()
        guard lowered.hasPrefix("http://") || lowered.hasPrefix("https://") else { return nil }
        var anchor = Substring(word)
        while let last = anchor.last {
            let opens: (Character) -> Int = { open in anchor.filter { $0 == open }.count }
            if ".,;:!?".contains(last) {
                anchor = anchor.dropLast()
            } else if last == ")", opens("(") < opens(")") {
                anchor = anchor.dropLast()
            } else if last == "]", opens("[") < opens("]") {
                anchor = anchor.dropLast()
            } else {
                break
            }
        }
        guard !anchor.isEmpty, let url = URL(string: String(anchor)) else { return nil }
        return (String(anchor), url, String(word.dropFirst(anchor.count)))
    }
}

/// EXP-1324: a tool call as its Trace line (`Trace.tool`, size sm): "Ran
/// bun test", "Reading README.md", another tool's name + detail. A settled
/// call that PRINTED something (an `execute`'s output) is a Trace collapsible
/// whose content is the Output CodeBlock (`ansi` for a command, destructive
/// when the call failed); the RUNNING call is its line alone (EXP-1206: the
/// transcript never jumps while a command prints). A settled command whose
/// output parses as a test run with a failure IS the failed-tests line.
struct ToolRow: View {
    let name: String
    let detail: String?
    /// EXP-785: the call failed — the line tints destructive.
    var failed: Bool = false
    /// EXP-787: a row INSIDE an expanded group (kept for the call sites; the
    /// Trace's own `lineGap` spaces nested lines now).
    var nested: Bool = false
    /// EXP-846: the call SETTLED — a `tool_update` status landed.
    var settled: Bool = false
    /// EXP-846: the result an Exponential MCP call distilled. Nil otherwise.
    var preview: AgentToolPreview? = nil
    /// EXP-846: the run's team + where a tapped issue preview goes.
    var refs: AgentIssueRefContext? = nil
    /// EXP-895: what an `execute` call PRINTED (redacted, tail-cut).
    var output: String? = nil
    /// EXP-895: this call is the ONE still running (`AgentFeed.liveToolRowId`).
    var live: Bool = false
    /// The contract `toolKind` (nil = `other`).
    var kind: String? = nil
    /// A settled `execute`'s output parsed as a test run — ONCE, when its
    /// settle landed (`AgentSessionModel.testResults`), never per render.
    var testResults: TestResults? = nil
    /// #EDE-130: the feed item find in chat paints this line as (nil = none).
    var findId: Int? = nil

    @Environment(\.findPaint) private var findPaint

    var body: some View {
        // EXP-846: one of OUR OWN MCP tools keeps its own sentence + mark (as
        // a Trace line); a FAILED call is the generic destructive line.
        if !failed, let display = ExpToolDisplay.resolve(toolName: name) {
            ExpToolRow(
                display: display,
                subject: detail,
                settled: settled,
                preview: preview,
                refs: refs
            )
        } else {
            genericRow
        }
    }

    private var line: TraceLineModel {
        Trace.tool(
            toolKind: kind ?? "other", name: name, detail: detail,
            settled: settled,
            failed: failed
        )
    }

    /// Anything to disclose — never while the call still runs (EXP-1206).
    private var shownOutput: String? {
        guard let output, !live, !output.isEmpty else { return nil }
        return output
    }

    private var failedTests: TraceLineModel? {
        guard settled, kind == "execute", shownOutput != nil else { return nil }
        return Trace.failedTests(testResults)
    }

    /// #EDE-130 (find-in-chat.json): the line with find's marks on its
    /// title and, while its output matches, `outputHint` beside it.
    private func findLine(_ model: TraceLineModel) -> some View {
        let mark = findId.flatMap { id in findPaint?.mark(id) }
        let hint = findId.flatMap { id in findPaint?.outputHits[id] }.map(FindInChat.outputHint)
        let shown = hint.map { TraceLineModel(icon: model.icon, title: model.title, description: $0, status: model.status) } ?? model
        return TraceLine(shown, size: .sm)
            .environment(\.traceTitleMarks, mark.flatMap { FindMarks.title(model.title, mark: $0) })
    }

    @ViewBuilder
    private var genericRow: some View {
        TraceStack(size: .sm) {
            // A settled test run with failures IS its failed-tests line
            // (trace.json), opening onto the same output — it replaces the
            // call's own "Ran …" line, as on web, desktop and Android.
            if let failedTests, let shownOutput {
                TraceCollapsible(size: .sm, accessibilityId: "agent-tool-row") {
                    findLine(failedTests)
                } content: {
                    CodeBlockView(shownOutput, language: .ansi, destructive: true)
                }
            } else if let shownOutput {
                TraceCollapsible(size: .sm, accessibilityId: "agent-tool-row") {
                    findLine(line)
                } content: {
                    CodeBlockView(
                        shownOutput,
                        language: kind == "execute" ? .ansi : .plain,
                        destructive: failed
                    )
                }
            } else {
                findLine(line)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        // An output stop (or a paged-in one) rings the row.
        .waitingHighlight(findId != nil && findPaint?.ring == findId)
    }
}

/// EXP-846 — an **Exponential MCP call** in the transcript.
///
/// The agent works the tracker constantly (`exponential_issues_create`,
/// `exponential_pr_open`, `exponential_comments_create`, …) and those rows used
/// to read as `mcp__exponential__exponential_issues_create` beside a generic
/// tool glyph. This row is our own: the Exponential mark, the contract's
/// caption (progressive while the call is in flight, done once it settled), the
/// subject the publisher named, and — on completion — a small preview of what
/// the call actually produced, keyed on the contract's result KIND:
///
///   issue                         → the issue pill the `#EXP-1` refs draw,
///                                   resolved off the store and tappable
///   pr                            → a link row opening the pull request
///   list                          → "N results"
///   session/board/action          → a name chip
///   results                       → an `Open Results` button (EXP-933)
///   picture                       → the shown picture as ONE tile (EXP-1172)
///   none                          → the caption alone
///
/// EXP-920: a preview that carries `refs` (what the answer touched, one
/// entity each) draws `EntityRefChips` instead — one chip per ref, a tap
/// opens its preview sheet — and the kinds above only serve older publishers.
///
/// Nothing is forced: a call that reported no preview is the mark plus its
/// caption, which is already the whole story for a delete or an update.
/// Hand-mirrored ×4 (web `agent-feed` rows, desktop `steer` feed, Android
/// `AgentFeed`); every string comes from `ExpToolDisplay`, never from here.
private struct ExpToolRow: View {
    let display: ExpToolDisplay
    /// The subject the publisher put on the call's `detail` (the contract's
    /// `subjectKey` input — an issue title, a board name).
    let subject: String?
    let settled: Bool
    let preview: AgentToolPreview?
    let refs: AgentIssueRefContext?

    @Environment(\.openURL) private var openURL
    @Environment(\.sessionResultsRaw) private var sessionResultsRaw

    /// EXP-1172: a settled `sessions_show` call's picture, by the attachment
    /// id its answer carried — nil while the upload is still in flight.
    private var inlinePicture: SessionResultEntry? {
        guard settled, display.result == .picture, let id = preview?.id else { return nil }
        return sessionResultPicture(sessionResultsRaw, attachmentId: id)
    }

    private var trimmedSubject: String? {
        guard let subject else { return nil }
        let text = subject.trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty ? nil : text
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            // EXP-1324: the contract's sentence + our mark, as a Trace line
            // (the subject is its muted description).
            TraceLine(
                title: display.caption(settled: settled),
                description: trimmedSubject,
                status: settled ? nil : .running,
                size: .sm
            ) {
                ExpLogoMark(size: Trace.Geometry.sm.icon)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            // Only a SETTLED call has a result; a preview that arrived early
            // (the publisher only sends one with a status) waits for it.
            if settled, let preview {
                previewRow(preview)
            }
            // EXP-1172: a settled `sessions_show` call draws its picture as
            // ONE tile under the row, once it is in the synced results.
            if let inlinePicture {
                SessionInlinePicture(entry: inlinePicture)
                    .padding(.top, 4)
            }
        }
    }

    @ViewBuilder
    private func previewRow(_ preview: AgentToolPreview) -> some View {
        // EXP-920: a publisher that named what the answer touched gets one
        // chip per entity (a tap opens its preview); a pre-EXP-920 preview
        // keeps the single-subject rendering below, untouched.
        if !preview.refs.isEmpty {
            EntityRefChips(refs: preview.refs, context: refs)
        } else {
            legacyPreviewRow(preview)
        }
    }

    @ViewBuilder
    private func legacyPreviewRow(_ preview: AgentToolPreview) -> some View {
        switch display.result {
        case .issue:
            ExpToolIssuePreview(
                identifier: preview.identifier, title: preview.title, refs: refs
            )
        case .pr:
            if let address = preview.url, let link = URL(string: address) {
                prRow(link, label: address)
            }
        case .list:
            if let count = preview.count {
                Text(count == 1 ? "1 result" : "\(count) results")
                    .font(.expCaption2)
                    .foregroundStyle(.ink(TextOpacity.tertiary))
            }
        case .results, .picture:
            // The `Open Results` button / the inline tile below the row IS
            // its preview (EXP-933 / EXP-1172).
            EmptyView()
        case .session, .board, .action, .comment, .prompt, .agent, .event:
            // A name/identifier chip — never a bare uuid: an id the reader
            // cannot place says less than the caption already did.
            if let name = preview.title ?? preview.identifier {
                GlassPill(name, size: .sm)
            }
        case ExpToolResultKind.none:
            EmptyView()
        }
    }

    /// The PR the call opened/merged — tapping leaves for GitHub, the one
    /// surface that owns a pull request.
    private func prRow(_ url: URL, label: String) -> some View {
        Button {
            openURL(url)
        } label: {
            HStack(spacing: 6) {
                AppIcon(AppIcons.prOpen, size: 11)
                    .foregroundStyle(DesignTokens.Semantic.green)
                Text(label)
                    .font(.expCaption2)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 0)
                AppIcon(AppIcons.uiExternalLink, size: 10)
                    .foregroundStyle(.ink(TextOpacity.tertiary))
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .glassRow()
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Open the pull request")
    }
}

/// EXP-846: the issue an Exponential call landed on, drawn as the SAME pill a
/// `#EXP-1` ref wears — status glyph, mono identifier, title — and tappable
/// into the issue when the row has synced to this phone.
///
/// The title comes off the STORE when the issue is there (so it is the current
/// one, not whatever the agent saw), and falls back to the publisher's own
/// preview otherwise: a brand-new issue on a phone that has not synced it yet
/// still reads as `EXP-42 · Fix the merge queue` instead of vanishing.
private struct ExpToolIssuePreview: View {
    let identifier: String?
    let title: String?
    let refs: AgentIssueRefContext?

    @Environment(\.accountId) private var accountId

    /// The synced issue behind the identifier, resolved through the same memo
    /// the editors' chip pass uses. `@MainActor` because that memo is — a View's
    /// `body` already is, so only this helper needs saying so.
    @MainActor
    private var resolved: IssueRefLookup.Chip? {
        guard let refs, let identifier, !identifier.isEmpty else { return nil }
        return IssueRefChipCache.chip(
            identifier, scope: refs.scope, db: refs.db, accountId: accountId
        )
    }

    /// Nothing to open: an issue outside this phone's synced scope (or a call
    /// that named no identifier at all) stays a label, not a dead button.
    @MainActor
    private var openAction: (() -> Void)? {
        guard let chip = resolved, let refs else { return nil }
        return { refs.onOpen(chip.issueId) }
    }

    var body: some View {
        let chip = resolved
        // EXP-885: the SHARED badge, at the transcript's measure so it reads as
        // the same object as a `#EXP-1` chip in the narration above it. An
        // unresolved issue keeps the generic issue glyph in the muted token
        // colour — there is no status to show, but the chip is still a chip.
        let badge = IssueChip(
            identifier: identifier,
            title: chip?.title ?? title,
            iconName: chip?.status.iconName ?? AppIcons.uiIssue,
            statusColor: chip?.status.color,
            bodySize: DesignTokens.Transcript.bodySize,
            onTap: openAction
        )
        HStack(spacing: 0) {
            badge
            Spacer(minLength: 0)
        }
    }
}

/// A run of ≥2 consecutive tool calls collapsed into one "N tool calls" row
/// (EXP-97), expandable to the individual rows. While the run is the trailing
/// row of a live session, the latest call stays visible under the count so
/// the viewer still sees live progress.
struct ToolGroupRow: View {
    let items: [AgentFeedItem]
    let liveTail: Bool
    /// EXP-846: what an Exponential call's issue preview resolves against (the
    /// run's team) and where a tap on it goes. Nil keeps the preview textual.
    var refs: AgentIssueRefContext? = nil
    /// The model's parsed test runs by call id (`AgentSessionModel.testResults`).
    var testResults: [String: TestResults] = [:]

    @State private var expanded = false
    /// #EDE-130: a stop inside the fold opens it (it stays open, like a tap).
    @Environment(\.findPaint) private var findPaint

    private var findOpens: Bool {
        guard let open = findPaint?.openGroups, !open.isEmpty else { return false }
        return items.contains { open.contains($0.id) }
    }

    /// EXP-785: the collapsed caption is what the calls DID ("Ran 3 commands
    /// · edited 2 files"), the one summary every client derives from the
    /// contract fixture, not a bare count.
    private var caption: String {
        ToolGroupSummary.summarize(items.compactMap { item in
            guard case let .tool(_, _, detail, _, _, kind, _, failed, _, _, _, _, _) = item
            else { return nil }
            return ToolCallSummary(kind: kind ?? "other", detail: detail, failed: failed)
        })
    }

    /// EXP-1324: the group is a Trace collapsible: the tool glyph + the
    /// contract caption; open, its calls are Trace lines on the rail.
    private var groupFailed: Bool {
        items.contains { item in
            if case let .tool(_, _, _, _, _, _, _, failed, _, _, _, _, _) = item { return failed }
            return false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            TraceCollapsible(size: .sm, open: $expanded, accessibilityId: "agent-tool-group") {
                TraceLine(
                    TraceLineModel(icon: Trace.Icons.tool, title: caption, description: nil, status: nil),
                    size: .sm
                )
            } content: {
                ForEach(items) { item in
                    if case let .tool(
                        id, name, detail, _, callId, kind, settled, failed, _, preview, output, _, _
                    ) = item {
                        // EXP-1206: inside the group too, the RUNNING call
                        // is its line alone.
                        ToolRow(
                            name: name, detail: detail, failed: failed,
                            nested: true,
                            settled: settled, preview: preview, refs: refs,
                            output: output, live: liveTail && id == items.last?.id,
                            kind: kind,
                            testResults: callId.flatMap { testResults[$0] },
                            findId: id
                        )
                    }
                }
            }
            // The live tail: while the run is the trailing row of a live
            // session, the latest call shows under the collapsed caption.
            if !expanded, liveTail, let last = items.last,
               case let .tool(_, name, detail, _, callId, kind, settled, failed, _, preview, output, _, _) = last {
                ToolRow(
                    name: name, detail: detail, failed: failed, nested: true,
                    settled: settled, preview: preview, refs: refs,
                    output: output, live: true, kind: kind,
                    testResults: callId.flatMap { testResults[$0] }
                )
                .padding(.leading, Trace.Geometry.sm.contentInset)
                .padding(.top, Trace.Geometry.sm.contentTop)
            }
        }
        .onChange(of: findOpens, initial: true) { _, open in
            if open { expanded = true }
        }
    }
}

/// #EXP-1873 + #FEED-317 (transcript-grouping.json): a run of quiet
/// schedule ticks = THE tool-group row (the Trace sm collapsible `ToolGroupRow`
/// draws): the schedule glyph + `checkInLabel(n, first, last)`; n > 1 opens
/// (closed by default) to one line per tick, oldest first; n = 1 never opens.
/// `times` = each tick's `HH:mm` (nil = unknown), oldest first.
struct ScheduleRunRow: View {
    let times: [String?]

    private var icon: some View {
        AppIcon(AppIcons.triggerSchedule, size: TraceSize.sm.geometry.icon)
    }

    private func line(_ title: String) -> some View {
        TraceLine(title: title, size: .sm) { icon }
    }

    var body: some View {
        let label = TranscriptGrouping.checkInLabel(
            count: times.count, first: times.first ?? nil, last: times.last ?? nil
        )
        if times.count > 1 {
            TraceCollapsible(size: .sm, accessibilityId: "session-schedule-run") {
                line(label)
            } content: {
                ForEach(Array(times.enumerated()), id: \.offset) { _, time in
                    line(TranscriptGrouping.checkInLabel(count: 1, first: time, last: time))
                }
            }
        } else {
            line(label)
                .accessibilityIdentifier("session-schedule-run")
        }
    }
}

/// #EDE-130 (find-in-chat.json): a bubble's find marks (genUI's
/// `highlight` on its markdown, the current match when it is the current
/// stop's row) and its ring when a landing rings it.
struct FindRowMark: ViewModifier {
    let id: Int
    @Environment(\.findPaint) private var findPaint

    func body(content: Content) -> some View {
        content
            .environment(\.findMark, findPaint?.mark(id))
            .waitingHighlight(findPaint?.ring == id)
    }
}

/// EXP-948 — a run of consecutive calls to the SAME Exponential MCP tool,
/// collapsed into ONE row of our own: the Exponential mark every single call of
/// ours already wears, plus the contract's plural caption ("Reading 3 issues" →
/// "Read 3 issues · 1 failed"), expandable to the individual rows.
///
/// Our own calls never join a generic "N other tools" fold (`AgentFeed`'s
/// projection breaks a tool run on them), so this is the only place a pile of
/// them can collapse — and it says WHAT they did.
struct ExpToolGroupRow: View {
    let items: [AgentFeedItem]
    /// EXP-846: what an Exponential call's issue preview resolves against (the
    /// run's team) and where a tap on it goes. Nil keeps the preview textual.
    var refs: AgentIssueRefContext? = nil

    @State private var expanded = false
    @Environment(\.sessionResultsRaw) private var sessionResultsRaw

    /// The contract's own sentence — `ExpToolGroup.caption`, locked ×4 by the
    /// shared fixture.
    private var caption: String { ExpToolGroup.caption(items) }

    /// EXP-1172: a run of `sessions_show` calls keeps its pictures visible
    /// while FOLDED — each settled, non-failed call's picture (by its
    /// `preview.id`) in call order; a picture never hides in a fold. Expanded,
    /// the single rows carry their own tiles, so this strip is empty.
    private var foldedPictures: [SessionResultEntry] {
        guard !expanded else { return [] }
        return items.compactMap { item in
            guard case let .tool(_, name, _, _, _, _, settled, failed, _, preview, _, _, _) = item,
                  settled, !failed,
                  ExpToolDisplay.resolve(toolName: name)?.result == .picture
            else { return nil }
            return sessionResultPicture(sessionResultsRaw, attachmentId: preview?.id)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // EXP-1324: a Trace collapsible — our mark + the contract's
            // plural sentence; open, the calls are Trace lines on the rail.
            TraceCollapsible(size: .sm, open: $expanded, accessibilityId: "agent-exp-tool-group") {
                TraceLine(title: caption, size: .sm) {
                    ExpLogoMark(size: Trace.Geometry.sm.icon)
                }
            } content: {
                ForEach(items) { item in
                    if case let .tool(
                        _, name, detail, _, _, kind, settled, failed, _, preview, output, _, _
                    ) = item {
                        ToolRow(
                            name: name, detail: detail, failed: failed,
                            nested: true,
                            settled: settled, preview: preview, refs: refs,
                            output: output, kind: kind
                        )
                    }
                }
            }
            let pictures = foldedPictures
            if !pictures.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(Array(pictures.enumerated()), id: \.offset) { _, picture in
                        SessionInlinePicture(entry: picture)
                    }
                }
                .padding(.top, 8)
            }
        }
    }
}

/// EXP-916 — one PROJECTED row of a subagent's lane: its edited-files card, or
/// one item of its conversation. The lane runs through `AgentFeed.laneRows`, so
/// a subagent's edits fold into the same card the main transcript draws instead
/// of one tool row per file.
struct SubagentLaneRow: View {
    let row: AgentFeedRow
    let context: AgentMarkdownContext
    /// EXP-787: inside an expanded group the conversation keeps its own
    /// compact rhythm; the focused-subagent list spaces its rows with the
    /// transcript's gap ladder instead.
    var nested: Bool = true
    /// The run is working a turn: a Reasoning line shimmers only then (a
    /// `started` whose `ended` never came reads settled once the turn ends).
    var live: Bool = true
    /// The model's parsed test runs by call id (`AgentSessionModel.testResults`).
    var testResults: [String: TestResults] = [:]
    /// #EXP-1736: the subagent's name on its group's first bubble (its own
    /// tab only); nil = none.
    var author: String? = nil
    /// #EXP-1876: its group's first bubble wears THE tail.
    var tail: Bool = false
    /// #EXP-2074: the lane's Express path (nil = its prose read whole).
    var express: ExpressLane? = nil

    var body: some View {
        switch row {
        case let .edits(items):
            // A digest inside someone else's transcript: no row of it is the
            // live one — the subagent's own tab is where its work is read.
            EditedFilesCard(items: items)
                .padding(.vertical, nested ? 2 : 0)
        case let .expRun(items):
            // EXP-948: the lane folds its own Exponential runs the same way.
            ExpToolGroupRow(items: items, refs: context.issueRefs)
                .padding(.vertical, nested ? 2 : 0)
        case let .single(item):
            SubagentItemRow(
                item: item, context: context, nested: nested, live: live, testResults: testResults,
                author: author, tail: tail, express: express
            )
        default:
            EmptyView()
        }
    }
}

/// EXP-773: one row of a subagent's conversation — its prose, a turn
/// addressed to it, or one of its tool calls. Anything else a group somehow
/// collected renders nothing rather than crashing the feed.
struct SubagentItemRow: View {
    let item: AgentFeedItem
    let context: AgentMarkdownContext
    /// EXP-787: inside an expanded group the conversation keeps its own
    /// compact rhythm; the focused-subagent list spaces its rows with the
    /// transcript's gap ladder instead.
    var nested: Bool = true
    /// The run is working a turn (see `SubagentLaneRow.live`).
    var live: Bool = true
    var testResults: [String: TestResults] = [:]
    /// #EXP-1736: the bubble's name line in the subagent's own tab.
    var author: String? = nil
    /// #EXP-1876: its group's first bubble wears THE tail.
    var tail: Bool = false
    /// #EXP-2074: the lane's Express path (nil = its prose read whole).
    var express: ExpressLane? = nil

    var body: some View {
        content.padding(.vertical, nested ? 2 : 0)
    }

    /// One prose run of a lane narration: the nested digest's line, or
    /// (#EXP-1736) THE message bubble in the subagent's own tab.
    @ViewBuilder
    private func narrationBubble(_ text: String, author: String?, tail: Bool, time: String?) -> some View {
        if nested {
            NarrationBubble(text: text, context: context)
        } else {
            MessageBubble(side: .other, author: author, time: time, tail: tail) {
                Group {
                    AgentMarkdownText(text: text, context: context, streaming: false, hugsWidth: true)
                }
            }
        }
    }

    @ViewBuilder
    private var content: some View {
        switch item {
        case let .tool(_, name, _, _, _, kind, settled, failed, diff, _, _, script, _)
            where ScriptCards.isScriptCall(name: name, toolKind: kind):
            // EXP-1279: a lane's code-mode call is its Script card too.
            ScriptCallRow(settled: settled, failed: failed, script: script, diff: diff)
        case let .tool(_, name, _, _, _, _, _, _, _, _, _, _, _) where TranscriptGrouping.traceNotice(name) != nil:
            // #EXP-1864: a notice = THE inline marker on its own line.
            TranscriptMarkerRow(label: TranscriptGrouping.traceNotice(name) ?? "")
        case let .tool(_, name, detail, _, callId, kind, settled, failed, _, preview, output, _, _):
            // A subagent's rows are a digest inside the main transcript — its
            // own tab is where its work is read — so none of them is the live
            // row here; the reader's tap still opens one.
            ToolRow(
                name: name, detail: detail, failed: failed,
                settled: settled, preview: preview, refs: context.issueRefs,
                output: output, kind: kind,
                testResults: callId.flatMap { testResults[$0] }
            )
        case let .thought(_, _, running, durationMs, _):
            // The main lane's rule: shimmer only while the run works.
            TraceLine(Trace.reasoning(running: running && live, durationMs: durationMs), size: .sm)
        case let .narration(_, text, _, _, _) where TranscriptGrouping.isBlankText(text):
            // #FEED-256: a blank narration draws nothing.
            EmptyView()
        case let .narration(id, text, messageId, _, at):
            let time = at.map { GlassTimeRow.formatted(Date(timeIntervalSince1970: Double($0) / 1000)) }
            // #EXP-2074 (chat-express.json): a subagent's text with Express
            // blocks = its segments in ONE sender group, the main lane's
            // path (name + tail on the first segment, the time on the last
            // prose bubble).
            if let express, let split = express.split(id: id, messageId: messageId, text: text) {
                ExpressSegmentsView(
                    rowKey: split.key, segments: split.segments, messageId: split.messageId,
                    onAction: express.onAction
                ) { prose, first, last in
                    narrationBubble(prose, author: first ? author : nil, tail: first && tail, time: last ? time : nil)
                }
            } else {
                // #EXP-1736: the subagent's own tab = THE message bubble.
                narrationBubble(text, author: author, tail: tail, time: time)
            }
        case let .apiError(_, message, errorType, _):
            ApiErrorRow(message: message, errorType: errorType)
        case let .userMessage(_, text, _, at):
            // #EXP-1864: every bubble its `HH:mm`.
            UserMessageBubble(
                text: text, context: context,
                caption: at.map { GlassTimeRow.formatted(Date(timeIntervalSince1970: Double($0) / 1000)) },
                tail: tail
            )
        default:
            EmptyView()
        }
    }
}

/// A stray subagent marker (EXP-249) — a `completed` whose `started` fell off
/// the top of the feed, or a start with nothing published under it yet; also
/// the focused tab's header. EXP-1324: the subagent Trace line.
struct SubagentRow: View {
    let agentType: String
    /// EXP-847: the spawn's own description, when it named one.
    var title: String? = nil
    let status: AgentSubagentStatus
    let detail: String?
    var durationMs: Int? = nil
    /// The run is working a turn: an unfinished subagent shimmers only then.
    var live: Bool = true

    var body: some View {
        SubagentTraceLine(
            label: SubagentTraceLine.label(agentType),
            running: status != .completed && live, durationMs: durationMs
        )
    }
}

/// EXP-1324: THE subagent line — "Running the Explore agent" → "Ran the
/// Explore agent" + the duration as the outline Badge.
struct SubagentTraceLine: View {
    let label: String
    let running: Bool
    var durationMs: Int? = nil
    /// Tap = open the subagent's own tab (the line then carries a chevron).
    var onOpen: (() -> Void)? = nil

    /// The line names the agent TYPE ("Ran the Explore agent", web parity);
    /// the wire's fallback type reads as the unnamed "Ran a subagent".
    static func label(_ agentType: String) -> String {
        let type = agentType.trimmingCharacters(in: .whitespaces)
        return type == AgentFeed.subagentFallbackType ? "" : type
    }

    var body: some View {
        let model = Trace.subagent(
            label: label, running: running, failed: false, durationMs: durationMs
        )
        let line = TraceLine(
            title: model.title, status: model.status, size: .sm,
            icon: { AppIcon(TraceIcons.glyph(model.icon), size: Trace.Geometry.sm.icon) },
            accessory: {
                if let badge = model.description { TraceBadge(badge, size: .sm) }
            }
        )
        if let onOpen {
            Button(action: onOpen) {
                HStack(spacing: Trace.Geometry.sm.chevronGap) {
                    line
                    AppIcon(AppIcons.traceChevron, size: Trace.Geometry.sm.icon)
                        .foregroundStyle(DesignTokens.Palette.mutedForeground)
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("agent-subagent-line")
        } else {
            line.frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// A permission prompt the agent hit (EXP-249) — INFORMATIONAL only: the
/// approval lives in the desktop's own TUI, there is nothing to answer here.
/// A transient API error the agent hit mid-turn (`api_error`): a quiet
/// inline row — never the rate-limit banner, never a wall. The message is
/// plain text (it is the CLI's own words, not markdown).
struct ApiErrorRow: View {
    let message: String
    let errorType: String?

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            AppIcon(AppIcons.uiWarning, size: 11)
                .foregroundStyle(DesignTokens.Palette.destructive.opacity(0.7))
                .padding(.top, 2)
            Text(verbatim: message)
                .font(.expCaption)
                .foregroundStyle(.ink(TextOpacity.secondary))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let errorType, !errorType.isEmpty {
                Text(verbatim: errorType.replacingOccurrences(of: "_", with: " "))
                    .font(.expCaption2)
                    .foregroundStyle(.ink(TextOpacity.tertiary))
                    .padding(.top, 1)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

struct PermissionRow: View {
    let tool: String
    let detail: String?

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            AppIcon(AppIcons.uiPermission, size: 11)
                .foregroundStyle(DesignTokens.Semantic.yellow)
                .padding(.top, 2)
            VStack(alignment: .leading, spacing: 2) {
                Text("Permission requested · \(tool)")
                    .transcriptToolText(.medium)
                    .foregroundStyle(.ink)
                if let detail {
                    Text(detail)
                        .font(.expCaption2)
                        .foregroundStyle(.ink(TextOpacity.tertiary))
                        .lineLimit(2)
                }
                Text("Approve on the desktop, or reply below to continue.")
                    .font(.expCaption2)
                    .foregroundStyle(.ink(TextOpacity.tertiary))
            }
            Spacer(minLength: 0)
        }
    }
}

/// EXP-724: the quiet marker a finished compaction leaves in the feed, so the
/// gap in the conversation above it stays explained after the strip is gone.
/// Centered and muted — it is punctuation, not a turn. `compactedLabel` is
/// byte-identical on all four clients. #EXP-1772: THE inline marker ×4, a
/// system input's too (`label` = transcript-grouping.json `copy.markers`).
struct TranscriptMarkerRow: View {
    var label: String = AgentFeed.compactedLabel

    var body: some View {
        // The web row: the label between two hairlines (`bg-border/60`).
        HStack(spacing: 8) {
            hairline
            Text(label)
                .transcriptToolText()
                .foregroundStyle(.ink(TextOpacity.tertiary))
                .layoutPriority(1)
            hairline
        }
        .accessibilityElement(children: .combine)
    }

    private var hairline: some View {
        Rectangle()
            .fill(DesignTokens.Palette.border.opacity(0.6))
            .frame(height: 1)
            .frame(maxWidth: .infinity)
    }
}

/// EXP-724: a steered slash command in the feed. It is a control action, not
/// prose, so it gets a compact pill on the human side of the conversation
/// instead of a markdown bubble: `square-slash` · mono `/name` · muted args.
struct CommandPill: View {
    let command: SlashCommand
    /// The message as sent — everything after the command token is its
    /// argument.
    let text: String

    /// Everything after the command token — the match ran on that first
    /// whitespace token, so the rest of the message is exactly the argument.
    private var arguments: String {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let space = trimmed.firstIndex(where: { $0.isWhitespace }) else { return "" }
        return String(trimmed[space...]).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        HStack {
            Spacer(minLength: 32)
            HStack(spacing: 6) {
                AppIcon(AppIcons.codingCommand, size: 11)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                Text(command.token)
                    .font(.expMono(.caption))
                    .foregroundStyle(.ink)
                if !arguments.isEmpty {
                    Text(arguments)
                        .font(.expCaption2)
                        .foregroundStyle(.ink(TextOpacity.tertiary))
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .glassRow()
        }
    }
}

// MARK: - Follow-scroll geometry

/// #EXP-1625: what one transcript row renders from. `volatile` rows never
/// compare equal (they read state the key does not carry).
struct TranscriptRowKey: Equatable {
    let entry: TranscriptEntry
    /// #EXP-1736: the row's sender + name line.
    let layout: TranscriptGrouping.RowLayout?
    let liveTail: Bool
    let liveTool: Int?
    let working: Bool
    let testResults: [TestResults?]
    let agent: String
    let cli: String?
    let volatile: Bool

    static func == (a: Self, b: Self) -> Bool {
        !a.volatile && !b.volatile
            && a.liveTail == b.liveTail && a.liveTool == b.liveTool && a.working == b.working
            && a.agent == b.agent && a.cli == b.cli
            && a.testResults == b.testResults && a.entry == b.entry && a.layout == b.layout
    }
}

/// #EXP-1625: one transcript row behind an equality gate (`.equatable()`):
/// a pass of the list whose key for this row is unchanged skips the row's
/// body, whatever re-ran the list (the closures it builds compare unequal
/// by construction, so without the gate every visible row re-evaluated).
struct TranscriptRowSlot<Content: View>: View, Equatable {
    let key: TranscriptRowKey
    @ViewBuilder let content: () -> Content

    nonisolated static func == (a: Self, b: Self) -> Bool { a.key == b.key }

    var body: some View {
        content()
    }
}

/// EXP-1358: an observation boundary. SwiftUI tracks `@Observable` reads
/// per view BODY; a `@ViewBuilder` closure invoked here is read by THIS
/// body, so the properties it touches re-render this slice alone, never the
/// view that built the closure.
struct BodySlice<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        content()
    }
}
