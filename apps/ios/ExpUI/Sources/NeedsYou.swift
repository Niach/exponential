import ExpCore
import SwiftUI

// #FEED-191 NEEDS YOU ×iOS (fixtures/needs-you.json; web `packages/ui/src/needs-you.tsx`,
// Android `ui/chats/NeedsYou.kt`): the model is ExpCore's `NeedsYou.rows`; these
// only paint it.
//
//   NeedsYouEntryRow  the first row of Chats (the Archived row's box)
//   NeedsYouList      one reading column of THE decision card (#EXP-2779:
//                     each entry answerable in place; the host draws the
//                     card), `layout.gap` apart, else THE EmptyState
//   NeedsYouCardShell an entry whose card is not read yet or unreadable here

/// THE ENTRY on phones: as tall as the Archived row, the glyph in the
/// needs-you tone centred in the lead disc's column (no disc), the title
/// `copy.entry`, the count Badge in the needs-you tone trailing.
public struct NeedsYouEntryRow: View {
    let count: Int

    public init(count: Int) {
        self.count = count
    }

    public var body: some View {
        ChatRowView(title: NeedsYou.Copy.entry, time: "", preview: nil, needsYouCount: count, leadDisc: false) {
            AppIcon(AppIcons.navNeedsYou, size: ChatListMetrics.archivedGlyph)
                .foregroundStyle(DesignTokens.Semantic.yellow)
        }
        .accessibilityIdentifier(NeedsYou.TestIds.entry)
    }
}

/// THE LIST (#EXP-2779, needs-you.json LIST): one reading column of
/// entries `layout.gap` apart, each THE decision card the host draws
/// (`card`), newest first; each entry carries its message's id, so a deep
/// link (`card=`) scrolls to it. No entry = THE EmptyState.
public struct NeedsYouList<Card: View>: View {
    let entries: [NeedsYou.Entry]
    let card: (NeedsYou.Entry) -> Card

    public init(entries: [NeedsYou.Entry], @ViewBuilder card: @escaping (NeedsYou.Entry) -> Card) {
        self.entries = entries
        self.card = card
    }

    public var body: some View {
        if entries.isEmpty {
            EmptyState(title: NeedsYou.Copy.empty, icon: AppIcons.navNeedsYou, size: .page)
                .frame(maxWidth: .infinity)
        } else {
            LazyVStack(spacing: CGFloat(NeedsYou.Layout.gap)) {
                ForEach(entries) { entry in
                    card(entry)
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier(NeedsYou.TestIds.row)
                        .id(entry.id)
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(NeedsYou.TestIds.list)
        }
    }
}

/// An entry whose card is on its way or that this install cannot read (a
/// private mirror, a locked card): THE card's shell with the caption, the
/// row's `title` as the headline (plus the skeleton lines while loading)
/// and the footer's Dismiss.
public struct NeedsYouCardShell: View {
    let row: NeedsYou.Row
    let loading: Bool
    let busy: Bool
    let list: DecisionListEntry
    let onOpenFull: (() -> Void)?
    let onDismiss: (() -> Void)?

    public init(
        row: NeedsYou.Row, loading: Bool, busy: Bool = false, list: DecisionListEntry,
        onOpenFull: (() -> Void)? = nil, onDismiss: (() -> Void)? = nil
    ) {
        self.row = row
        self.loading = loading
        self.busy = busy
        self.list = list
        self.onOpenFull = onOpenFull
        self.onDismiss = onDismiss
    }

    private var kind: DecisionCard.Kind { row.kind == .plan ? .plan : .question }

    public var body: some View {
        VStack(alignment: .leading, spacing: CGFloat(DecisionCard.Layout.gap)) {
            DecisionCardHeader(
                caption: DecisionCard.Copy.caption(kind, sessionName: row.chat, list: true),
                headline: DecisionCard.headline(kind: kind, title: row.title, folded: false),
                counter: nil,
                onOpenFull: kind == .plan ? onOpenFull : nil,
                list: list
            )
            if loading {
                SkeletonRows(rows: 2, rowHeight: 20, dot: false, dividers: false)
            }
            if let onDismiss {
                HStack {
                    DecisionGhostButton(DecisionCard.Copy.dismiss, action: onDismiss)
                        .disabled(busy)
                        .accessibilityIdentifier(DecisionCard.TestIds.dismiss)
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(CGFloat(DecisionCard.Layout.padding))
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassCard(cornerRadius: CGFloat(DecisionCard.Layout.radius))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DecisionCard.TestIds.card)
        .accessibilityLabel(row.title)
    }
}
