import ExpUI
import ExpCore
import SwiftUI

/// EXP-1170: what the shared property pickers read and write — the issue
/// face's view model (writes go to the server) and the New issue page's draft
/// model (writes stay local and autosave) both adopt it, so the two pages
/// open the SAME pickers over the same vocabulary.
@MainActor
protocol IssuePropertyActions: AnyObject {
    /// The team's statuses in render order (EXP-314).
    var teamStatuses: [ResolvedIssueStatus] { get }
    var pickedStatus: ResolvedIssueStatus { get }
    var pickedPriority: IssuePriority { get }
    /// #EXP-1383: the pick across both exclusive columns (a member or an agent).
    var pickedAssignee: IssueAssignee { get }
    /// The assignee picker's members, display-name ordered.
    var teamUsers: [UserEntity] { get }
    /// #EXP-1383: the team's agents, listed after the members.
    var teamAgents: [AgentDefinitionEntity] { get }
    /// The team's labels, name-sorted.
    var teamLabels: [LabelEntity] { get }
    var assignedLabelIds: Set<String> { get }
    /// The board picker's rows.
    var pickerBoards: [BoardEntity] { get }
    var pickedBoardId: String { get }

    func pickStatus(_ status: ResolvedIssueStatus)
    func pickPriority(_ priority: IssuePriority)
    func pickAssignee(_ assignee: IssueAssignee)
    func toggleLabelPick(_ labelId: String)
    func createLabelPick(named name: String)
}

/// The per-property pickers (EXP-1021; Status and Priority = THE genUI
/// Select, #EXP-2628) for every host: the face's chip box, the Properties
/// sheet stacked over it, and the New issue page (EXP-1170). Only the binding
/// and the two host-specific hand-offs differ:
/// - `onPickDuplicate`: non-nil offers the duplicate CATEGORY and intercepts
///   it (L27 — the face parks its canonical-issue picker); nil hides it (a
///   draft has nothing to be a duplicate of yet).
/// - `onSelectBoard`: the face parks the board for its "Move issue" confirm;
///   the draft passes nil (#EXP-2668: its board chip hosts the Select).
struct IssuePropertyPickers<Model: IssuePropertyActions>: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    let model: Model
    let child: Binding<IssuePropertyChild?>
    var boardPickerTitle: String = ScopePicker.SelectCopy.moveTitle
    var onPickDuplicate: (() -> Void)? = nil
    /// nil = no board picker here (#EXP-2668: the New issue page's board
    /// chip hosts THE scope Select itself).
    let onSelectBoard: ((BoardEntity) -> Void)?
    let onDismiss: () -> Void

    var body: some View {
        ZStack {
            // #EXP-2628: Status and Priority ARE THE genUI Select (issue-property-select.json).
            let statuses = model.teamStatuses.filter { onPickDuplicate != nil || $0.category != .duplicate }
            PropertySelectControl(
                // The team's own statuses in render order — the ONE picker
                // vocabulary (REV2-85, EXP-314).
                props: IssuePropertySelect.statusProps(
                    statuses: statuses.map(IssuePropertySelect.Status.init), value: model.pickedStatus.id
                ),
                open: issuePickerOpen(child, .status),
                hideTrigger: true,
                onDismiss: onDismiss
            ) { picked in
                guard let selected = statuses.first(where: { $0.id == picked }) else { return }
                // Duplicate CATEGORY = status interception (L27): picking
                // it hands off to the canonical-issue picker instead of
                // writing the status directly. The hand-off is promoted
                // on THIS picker's dismiss, never on a timer.
                if selected.category == .duplicate, let onPickDuplicate {
                    onPickDuplicate()
                } else if selected.id != model.pickedStatus.id {
                    model.pickStatus(selected)
                }
            }

            PropertySelectControl(
                props: IssuePropertySelect.priorityProps(value: model.pickedPriority.rawValue),
                open: issuePickerOpen(child, .priority),
                hideTrigger: true,
                onDismiss: onDismiss
            ) { picked in
                guard let selected = IssuePriority(rawValue: picked), selected != model.pickedPriority else { return }
                model.pickPriority(selected)
            }

            AssigneePicker(
                members: model.teamUsers.map(AssigneePickerMember.init),
                // S-3: another member's Assistant is never an assignee option.
                agents: model.teamAgents
                    .filter { AgentSettings.visibleAgent($0, me: deps.auth.userId(forAccountId: accountId)) }
                    .map(AssigneePickerAgent.init),
                // An EMPTY set is unassigned; the picker offers the row that
                // clears the pick and reports it back as nothing. An agent
                // row's value is `agent:<id>` (#EXP-1383).
                value: model.pickedAssignee.isUnassigned ? [] : [model.pickedAssignee.pickerValue],
                onChange: { picked in model.pickAssignee(IssueAssignee(pickerValue: picked.first)) },
                open: issuePickerOpen(child, .assignee),
                hideTrigger: true,
                onDismiss: onDismiss,
                trigger: { EmptyView() }
            )

            IssueLabelsPicker(
                labels: model.teamLabels,
                assignedIds: model.assignedLabelIds,
                open: issuePickerOpen(child, .labels),
                onDismiss: onDismiss,
                onToggle: { labelId in model.toggleLabelPick(labelId) },
                onCreate: { name in model.createLabelPick(named: name) }
            )

            if let onSelectBoard {
                MoveBoardPicker(
                    boards: model.pickerBoards,
                    selectedId: model.pickedBoardId,
                    open: issuePickerOpen(child, .moveBoard),
                    onDismiss: onDismiss,
                    title: boardPickerTitle,
                    onSelect: onSelectBoard
                )
            }
        }
    }
}

/// The issue face's side: every pick is a server write.
extension IssueDetailViewModel: IssuePropertyActions {
    var pickedStatus: ResolvedIssueStatus { resolvedStatus }
    var pickedPriority: IssuePriority { IssuePriority.from(issue?.priority) }
    var pickedAssignee: IssueAssignee {
        IssueAssignee(assigneeId: issue?.assigneeId, assigneeAgentId: issue?.assigneeAgentId)
    }
    /// Every board, the current one checked (#EXP-2265).
    var pickerBoards: [BoardEntity] { boards }
    var pickedBoardId: String { issue?.boardId ?? "" }

    func pickStatus(_ status: ResolvedIssueStatus) {
        Task { await setStatus(status) }
    }

    func pickPriority(_ priority: IssuePriority) {
        Task { await setPriority(priority) }
    }

    func pickAssignee(_ assignee: IssueAssignee) {
        Task { await setAssignee(assignee) }
    }

    func toggleLabelPick(_ labelId: String) {
        Task { await toggleLabel(labelId) }
    }

    func createLabelPick(named name: String) {
        Task { await createAndAssignLabel(name: name, color: autoLabelColor(for: name)) }
    }
}
