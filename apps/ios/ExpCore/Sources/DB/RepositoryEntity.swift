import Foundation
import GRDB

// MARK: - Repository (#EXP-2171)

extension RepositoryEntity {
    /// `ecode` = Exponential hosts it.
    public var isEcode: Bool { provider == "ecode" }

    /// The row's title (`repositoryRow.nameCases`).
    public var name: String { SidebarTree.repositoryName(fullName) }

    /// The effective default branch (the team's pin wins).
    public var branch: String { defaultBranchOverride ?? defaultBranch }

    /// Copy clone URL (`repositoryRow.cloneUrl`).
    public var cloneUrl: String { SidebarTree.repositoryCloneUrl(provider: provider, fullName: fullName) }
}

