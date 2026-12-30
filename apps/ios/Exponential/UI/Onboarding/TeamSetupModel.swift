import ExpCore
import ExpUI
import Foundation
import GRDB
import UIKit

/// #EXP-2277 (team-setup.json): the state of the ONE first-run / new-team /
/// join flow. The rules are ExpCore's `TeamSetup` (fixture-replayed); this
/// holds the steps' inputs and runs their primaries.
@MainActor
@Observable
final class TeamSetupModel {
    enum RepoChoice: Hashable {
        case use(String)
        case hosted
        case github
        case noCode
    }

    let accountId: String
    private let deps: AppDependencies

    private(set) var entry: TeamSetup.Entry
    var step: TeamSetup.Step
    /// The team the flow sets up (nil until the team step or the join ran).
    private(set) var teamId: String?
    private(set) var result: TeamSetup.Result
    /// The primary is running.
    private(set) var busy = false
    /// The board step created its board (no going back to it).
    private(set) var boardCreated = false

    // MARK: Team step

    var teamName = ""
    /// The picked image, uploaded right after teams.create.
    var teamImage: PendingCommentAttachment?
    var teamImagePreview: UIImage? { teamImage.flatMap { UIImage(data: $0.data) } }
    /// newTeam: the team the person came from, and its switch.
    let sourceTeamId: String?
    private(set) var sourceTeamName: String?
    private(set) var offersCopyFrom = false
    var copyFrom = true
    /// FEED-79: a refused name, inline.
    var teamError: String?

    // MARK: Board step

    let board = CreateBoardDraft()
    var repoChoice: RepoChoice = .hosted
    private(set) var linkedRepositories: [RepositoryEntity] = []
    /// teams.create linked the source team's repositories: wait for them.
    private var expectsLinkedRepositories = false

    // MARK: People step

    var emails: [String] = []
    var emailText = ""
    /// A failed invite keeps its chip with the error.
    private(set) var emailErrors: [String: String] = [:]
    private(set) var suggestions: [SetupPerson] = []
    var tickedPeople: Set<String> = []
    private(set) var inviteURL: URL?
    var linkCopied = false

    // MARK: Devices step

    private(set) var ownDevices: [SteerDevice] = []
    /// nil = the defaults (`TeamSetup.deviceRows`).
    var tickedDevices: [String]?
    private(set) var devicesLoaded = false

    // MARK: Join step

    let inviteToken: String?
    private(set) var invite: InvitePreview?
    private(set) var inviteError: String?
    var joinLink = ""
    var joinError: String?

    private var devicesTask: Task<Void, Never>?

    init(
        deps: AppDependencies,
        accountId: String,
        entry: TeamSetup.Entry,
        step: TeamSetup.Step? = nil,
        team: (id: String, name: String)? = nil,
        sourceTeamId: String? = nil,
        inviteToken: String? = nil
    ) {
        self.deps = deps
        self.accountId = accountId
        self.entry = entry
        self.step = step ?? TeamSetup.steps(entry)[0]
        self.teamId = team?.id
        self.result = TeamSetup.Result(team: team?.name ?? "")
        self.sourceTeamId = sourceTeamId
        self.inviteToken = inviteToken
        if let team { board.onNameChange(team.name) }
    }

    // MARK: - Navigation

    var steps: [TeamSetup.Step] { TeamSetup.steps(entry) }

    var progress: String? { TeamSetup.Copy.progress(entry: entry, step: step) }

    /// Back: never into a created team, a created board or the join.
    var canGoBack: Bool {
        guard let index = steps.firstIndex(of: step), index > 0, step != .done else { return false }
        let previous = steps[index - 1]
        if previous == .team || previous == .join { return teamId == nil }
        if previous == .board { return !boardCreated }
        return true
    }

    func back() {
        guard canGoBack, let index = steps.firstIndex(of: step) else { return }
        step = steps[index - 1]
    }

    private func advance() {
        guard let index = steps.firstIndex(of: step), index + 1 < steps.count else { return }
        step = steps[index + 1]
    }

    func skip() {
        guard TeamSetup.isSkippable(step) else { return }
        advance()
    }

    /// The welcome's two choices.
    func chooseCreate() { step = .team }

    func chooseJoin() {
        entry = .join
        step = .join
    }

    // MARK: - Primary

    /// #EXP-2973: the empty people form only skips.
    private var peopleNav: TeamSetup.PeopleNav {
        TeamSetup.peopleNav(count: inviteCount, linkCopied: linkCopied)
    }

    var showSkip: Bool {
        TeamSetup.isSkippable(step) && (step != .people || peopleNav.skip)
    }

    var showPrimary: Bool {
        switch step {
        case .join: !(inviteExpired || inviteUsed)
        case .people: peopleNav.primary != nil
        default: true
        }
    }

    var primaryLabel: String {
        switch step {
        case .people: peopleNav.primary ?? ""
        case .devices: TeamSetup.primaryLabel(.devices, count: newlySharedRows.count)
        case .join: TeamSetup.Copy.fill(TeamSetup.Copy.Join.accept, team: invite?.teamName ?? "")
        default: TeamSetup.primaryLabel(step, count: 0)
        }
    }

    var primaryEnabled: Bool {
        guard !busy else { return false }
        switch step {
        case .team: return !teamName.trimmingCharacters(in: .whitespaces).isEmpty
        case .board: return board.canCreate
        case .join:
            if inviteToken != nil { return invite != nil && !inviteExpired && !inviteUsed }
            return !joinLink.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        default: return true
        }
    }

    func primary() async {
        guard primaryEnabled else { return }
        busy = true
        defer { busy = false }
        switch step {
        case .team: await createTeam()
        case .board: await createBoard()
        case .people: await sendInvites()
        case .devices: await shareDevices()
        case .join: await join()
        default: advance()
        }
    }

    // MARK: - Team

    var slugPreview: String {
        let instance = deps.auth.accounts.first { $0.id == accountId }?.instanceUrl ?? ""
        let host = URL(string: instance)?.host() ?? instance
        return "\(host)/t/\(TeamSetup.slugPreview(teamName))"
    }

    /// newTeam: the source team's name and whether it has anything to copy.
    func loadCopyFrom() async {
        guard entry == .newTeam, let sourceTeamId, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let userId = deps.auth.userId
        let read = try? await pool.read { db -> (String?, Int, Int) in
            let name = try TeamEntity.fetchOne(db, key: sourceTeamId)?.name
            let repos = try RepositoryEntity.fetchAll(db).filter { $0.teamId == sourceTeamId && $0.provider == "github" }.count
            let devices = try DeviceEntity.listed(try DeviceEntity.fetchAll(db))
                .filter { $0.userId == userId && $0.sharedTeamIds.contains(sourceTeamId) }.count
            return (name, repos, devices)
        }
        guard let read else { return }
        sourceTeamName = read.0
        offersCopyFrom = read.0 != nil && TeamSetup.offersCopyFrom(linkedRepositories: read.1, sharedDevices: read.2)
    }

    private var copiesFrom: String? { offersCopyFrom && copyFrom ? sourceTeamId : nil }

    private func createTeam() async {
        let name = teamName.trimmingCharacters(in: .whitespaces)
        teamError = nil
        do {
            let created = try await deps.teamsApi.create(
                accountId: accountId, CreateTeamInput(name: name, copyFromTeamId: copiesFrom)
            )
            teamId = created.team.id
            result.team = created.team.name
            if !board.prefixEdited, board.name.isEmpty { board.onNameChange(created.team.name) }
            expectsLinkedRepositories = (created.linkedRepositories ?? 0) > 0
            // The upload path is owner-only, so it runs once the team exists;
            // a failed one is a toast and the flow goes on.
            if let file = teamImage {
                do {
                    _ = try await deps.attachmentsApi.uploadTeamImage(
                        accountId: accountId, teamId: created.team.id, data: file.data,
                        filename: file.filename, contentType: file.contentType
                    )
                } catch {
                    Toaster.shared.error(
                        FeedbackStates.Errors.title(verb: "upload", thing: "the team image"), description: error.trpcUserMessage
                    )
                }
            }
            // Membership changed: every shape's where clause rotated.
            await deps.syncManager.restartPipeline(accountId: accountId)
            advance()
        } catch {
            if error.trpcErrorCode == "BAD_REQUEST" {
                teamError = error.trpcUserMessage
            } else {
                Toaster.shared.error(FeedbackStates.Errors.title(verb: "create", thing: "the team"), description: error.trpcUserMessage)
            }
        }
    }

    // MARK: - Board

    /// The repositories the team already links (newTeam's copy-from), listed
    /// first; the default is the first of them, else a new hosted one.
    func loadLinkedRepositories() async {
        guard let teamId, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        // The copied links sync in right after the pipeline restart.
        for _ in 0..<(expectsLinkedRepositories ? 12 : 1) {
            let repos = (try? await pool.read { db in
                try RepositoryEntity.fetchAll(db).filter { $0.teamId == teamId && $0.provider == "github" }
            }) ?? []
            if !repos.isEmpty {
                linkedRepositories = repos.sorted { $0.sortOrder < $1.sortOrder }
                if repoChoice == .hosted, let first = linkedRepositories.first { repoChoice = .use(first.id) }
                return
            }
            try? await Task.sleep(for: .milliseconds(500))
        }
    }

    /// The hosted repository (name, id) a board try created.
    @ObservationIgnored private var hostedRepo: (name: String, id: String)?

    private func createBoard() async {
        guard let teamId else { return }
        var repository: String?
        switch repoChoice {
        case let .use(id):
            board.selectRepository(nil)
            board.repositoryId = id
            repository = linkedRepositories.first { $0.id == id }?.fullName
        case .hosted:
            let name = TeamSetup.slugPreview(board.name)
            do {
                // #EXP-2766 (web parity): a repository a try created whose
                // board then failed is reused; creating it again only failed
                // on its own name and left the step stuck.
                let id: String?
                if let hostedRepo, hostedRepo.name == name {
                    id = hostedRepo.id
                } else {
                    id = try await deps.repositoriesApi.create(
                        accountId: accountId, teamId: teamId, name: name, defaultBranch: "main", mirrorUrl: nil
                    )
                    hostedRepo = id.map { (name, $0) }
                }
                board.selectRepository(nil)
                board.repositoryId = id
                repository = name
            } catch {
                Toaster.shared.error(FeedbackStates.Errors.title(verb: "create", thing: "the repository"), description: error.trpcUserMessage)
                return
            }
        case .github:
            repository = board.inlineRepo?.fullName ?? board.repositoryId.flatMap { id in linkedRepositories.first { $0.id == id }?.fullName }
        case .noCode:
            board.selectRepository(nil)
        }
        guard await board.create(accountId: accountId, teamId: teamId, boardsApi: deps.boardsApi) != nil else { return }
        board.saving = false
        boardCreated = true
        result.board = .init(prefix: board.prefix.trimmingCharacters(in: .whitespaces), repository: repository)
        // The account is onboarded the moment a board exists (first).
        if entry == .first { try? await deps.onboardingApi.complete(accountId: accountId) }
        advance()
    }

    // MARK: - People

    /// Emails typed so far plus the text still in the field.
    private var pendingEmails: [String] {
        emails + TeamSetup.parseInviteEmails(emailText, existing: emails)
    }

    private var tickedEmails: [String] {
        suggestions.filter { tickedPeople.contains($0.userId) }.map { $0.email.lowercased() }
    }

    var inviteCount: Int {
        Set(pendingEmails + tickedEmails).count
    }

    /// Commits the field's text into chips (comma, space, return).
    func commitEmailText() {
        let added = TeamSetup.parseInviteEmails(emailText, existing: emails)
        guard !added.isEmpty || emailText.contains(where: { $0 == "," || $0 == " " || $0 == "\n" }) else { return }
        emails += added
        emailText = ""
    }

    func removeEmail(_ email: String) {
        emails.removeAll { $0 == email }
        emailErrors[email] = nil
    }

    func emailError(_ email: String) -> String? { emailErrors[email] }

    func loadSuggestions() async {
        guard entry == .newTeam, let teamId, suggestions.isEmpty else { return }
        suggestions = (try? await deps.teamsApi.setupPeople(accountId: accountId, teamId: teamId)) ?? []
    }

    /// The invite link row: minted on the first press, then copied.
    func copyInviteLink() async {
        guard let teamId else { return }
        if inviteURL == nil {
            do {
                let token = try await deps.teamInvitesApi.create(accountId: accountId, teamId: teamId)
                let instanceUrl = deps.auth.accounts.first { $0.id == accountId }?.instanceUrl
                inviteURL = WebLinks.invite(instanceUrl: instanceUrl, token: token)
            } catch {
                Toaster.shared.error(FeedbackStates.Errors.title(verb: "create", thing: "the invite link"), description: error.trpcUserMessage)
                return
            }
        }
        guard let inviteURL else { return }
        UIPasteboard.general.string = inviteURL.absoluteString
        linkCopied = true
    }

    private func sendInvites() async {
        commitEmailText()
        guard let teamId else { return }
        let all = Array(NSOrderedSet(array: emails + tickedEmails)) as? [String] ?? []
        guard !all.isEmpty else { return advance() }
        var failed: [String: String] = [:]
        var sent = 0
        for email in all {
            do {
                _ = try await deps.teamInvitesApi.create(accountId: accountId, teamId: teamId, email: email, name: nil)
                sent += 1
            } catch {
                failed[email] = error.trpcUserMessage
            }
        }
        result.invites += sent
        emailErrors = failed
        emails = emails.filter { failed[$0] != nil } + failed.keys.filter { !emails.contains($0) }.sorted()
        tickedPeople = tickedPeople.filter { id in suggestions.first { $0.userId == id }.map { failed[$0.email.lowercased()] != nil } ?? false }
        if failed.isEmpty { advance() }
    }

    // MARK: - Devices

    func observeDevices() {
        guard devicesTask == nil, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let userId = deps.auth.userId
        let observation = ValueObservation.tracking { db in
            try DeviceEntity.fetchAll(db)
        }
        devicesTask = Task { [weak self] in
            do {
                for try await rows in observation.values(in: pool) {
                    guard let self else { return }
                    self.ownDevices = DeviceQueries.compose(rows: rows, users: [], teamId: nil, userId: userId).filter(\.isMine)
                    self.devicesLoaded = true
                }
            } catch {}
        }
    }

    func stopDevices() {
        devicesTask?.cancel()
        devicesTask = nil
    }

    /// Own machines the step lists (desktop and server kinds).
    var deviceRows: [TeamSetup.DeviceRow] {
        TeamSetup.deviceRows(
            teamId: teamId ?? "",
            sourceTeamId: entry == .newTeam ? copiesFrom : nil,
            devices: ownDevices.map(TeamSetup.Device.init),
            ticked: tickedDevices
        )
    }

    func device(_ id: String) -> SteerDevice? { ownDevices.first { $0.deviceId == id } }

    func setDevice(_ id: String, shared: Bool) {
        var ticked = Set(tickedDevices ?? deviceRows.filter(\.checked).map(\.deviceId))
        if shared { ticked.insert(id) } else { ticked.remove(id) }
        tickedDevices = deviceRows.map(\.deviceId).filter { ticked.contains($0) }
    }

    private func sharedWithTeam(_ id: String) -> Bool {
        guard let teamId else { return false }
        return device(id)?.sharedTeamIds.contains(teamId) ?? false
    }

    /// Ticked rows not shared with the team yet (the primary's count).
    var newlySharedRows: [TeamSetup.DeviceRow] {
        deviceRows.filter { $0.checked && !sharedWithTeam($0.deviceId) }
    }

    var anyDeviceTicked: Bool { deviceRows.contains(where: \.checked) }

    private func shareDevices() async {
        guard let teamId else { return advance() }
        var shared: [TeamSetup.Result.SharedDevice] = []
        for row in deviceRows {
            let before = sharedWithTeam(row.deviceId)
            guard row.checked != before else { continue }
            do {
                try await deps.devicesApi.setShared(accountId: accountId, deviceId: row.deviceId, teamId: teamId, shared: row.checked)
                if row.checked, let device = device(row.deviceId) {
                    shared.append(.init(label: device.deviceLabel, badge: row.badge))
                }
            } catch {
                Toaster.shared.error(FeedbackStates.Errors.title(verb: "update", thing: "sharing"), description: error.trpcUserMessage)
                return
            }
        }
        result.devices += shared
        advance()
    }

    // MARK: - Join

    var inviteExpired: Bool {
        guard let expiresAt = invite?.expiresAt, let date = DevicesList.parseIso(expiresAt) else { return false }
        return date < Date()
    }

    var inviteUsed: Bool { invite?.acceptedAt != nil }

    func loadInvite() async {
        guard let inviteToken, invite == nil, inviteError == nil else { return }
        do {
            invite = try await deps.teamInvitesApi.getByToken(accountId: accountId, token: inviteToken)
        } catch {
            inviteError = error.trpcUserMessage
        }
    }

    private func join() async {
        let token: String
        if let inviteToken {
            token = inviteToken
        } else {
            guard let pasted = WebLinks.extractInviteToken(joinLink) else {
                joinError = "That doesn't look like an invite link or token."
                return
            }
            token = pasted
        }
        joinError = nil
        do {
            let preview = try? await deps.teamInvitesApi.getByToken(accountId: accountId, token: token)
            try await deps.teamInvitesApi.accept(accountId: accountId, token: token)
            await deps.syncManager.restartPipeline(accountId: accountId)
            teamId = preview?.teamId ?? invite?.teamId
            result.team = preview?.teamName ?? invite?.teamName ?? ""
            advance()
        } catch {
            if error.trpcErrorCode == "NOT_FOUND" {
                joinError = error.trpcUserMessage
            } else {
                Toaster.shared.error(FeedbackStates.Errors.title(verb: "join", thing: "the team"), description: error.trpcUserMessage)
            }
        }
    }

    // MARK: - Done

    var doneRows: [TeamSetup.DoneRow] { TeamSetup.doneRows(entry, result) }

    private(set) var teamIconUrl: String?

    func loadTeamIcon() async {
        guard let teamId, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        teamIconUrl = try? await pool.read { db in try TeamEntity.fetchOne(db, key: teamId)?.iconUrl }
    }
}
