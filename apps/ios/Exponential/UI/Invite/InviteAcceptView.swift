import ExpCore
import ExpUI
import SwiftUI

/// The invite landing page (#EXP-1632, web `/invite/$token`), since #EXP-2277
/// the team setup flow's `join` entry (team-setup.json): the invite preview
/// and Join {team}, then the devices step (a joiner who owns a machine shares
/// it here, one who owns none gets the device setup block), then done. Nothing
/// is accepted until the Join press; a used or expired invite says so in place
/// of it.
struct InviteAcceptView: View {
    let token: String

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId
    @Environment(\.dismiss) private var dismiss
    @Environment(SidebarTreeModel.self) private var tree: SidebarTreeModel?
    @State private var model: TeamSetupModel?

    var body: some View {
        Group {
            if let model {
                TeamSetupFlow(model: model) { teamId in
                    tree?.revealTeam = teamId
                    dismiss()
                }
            } else {
                AppBackground()
            }
        }
        .task {
            if model == nil {
                model = TeamSetupModel(deps: deps, accountId: accountId, entry: .join, inviteToken: token)
            }
        }
    }
}
