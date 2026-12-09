import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2628 (capture only, `-uiTestingStyleguide issue-status-select |
/// issue-priority-select | issue-estimate-select`): an issue's Status,
/// Priority and Estimate Select open over the builtin team statuses, the
/// way the chip box opens it (the trigger hidden, `open` driven).
struct IssuePropertySelectSpecimen: View {
    enum Property { case status, priority, estimate }

    let property: Property

    @State private var status = "builtin:in_progress"
    @State private var priority = IssuePriority.high
    @State private var estimate: Int? = 3
    @State private var open = true

    private static let statuses = IssueStatusResolver.teamStatusesOrFallback([])
        .filter { $0.category != .duplicate }

    private var props: CardJSON {
        switch property {
        case .status:
            IssuePropertySelect.statusProps(statuses: Self.statuses.map(IssuePropertySelect.Status.init), value: status)
        case .priority:
            IssuePropertySelect.priorityProps(value: priority.rawValue)
        case .estimate:
            IssuePropertySelect.estimateProps(scale: DomainContract.issueEstimationFibonacci, value: estimate)
        }
    }

    var body: some View {
        PropertySelectControl(props: props, open: $open, hideTrigger: true) { picked in
            switch property {
            case .status: status = picked
            case .priority: priority = IssuePriority(rawValue: picked) ?? .none
            case .estimate: estimate = IssuePropertySelect.estimateChange(picked)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 200, alignment: .leading)
        .padding(16)
    }
}

/// #EXP-2628 (capture only, `-uiTestingStyleguide issue-menu`): the issue
/// `…` menu's rows, Status / Priority / Estimate each an item carrying its
/// current value at the trailing edge (the item opens the Select).
struct IssueMenuSpecimen: View {
    var body: some View {
        let status = IssueStatusResolver.builtinDefault(for: .inProgress)
        VStack(alignment: .leading, spacing: 4) {
            GlassMenuItem("Share", icon: AppIcons.uiShare) {}
            GlassMenuItem(IssuePropertySelect.Copy.status, icon: status.iconName, value: status.name) {}
            GlassMenuItem(IssuePropertySelect.Copy.priority, icon: IssuePriority.high.iconName, value: IssuePriority.high.label) {}
            GlassMenuItem(
                IssuePropertySelect.Copy.estimate, icon: AppIcons.uiEstimate,
                value: IssueEstimate.label(3, scale: DomainContract.issueEstimationFibonacci)
            ) {}
            GlassMenuItem("Move to board", icon: AppIcons.navBoards) {}
            GlassMenuItem("Delete issue", icon: AppIcons.uiDelete, destructive: true) {}
        }
        .padding(.vertical, 6)
        .frame(width: 260)
        .background(GlassSheetTokens.background, in: RoundedRectangle(cornerRadius: GlassSheetTokens.cornerRadius))
        .padding(16)
    }
}
