import ExpCore
import ExpUI
import Foundation
import GRDB

/// EXP-825/EXP-1291: the ONE launcher's state — what Home's composer is
/// about to start, and the send. Every play button navigates here with an
/// `AgentComposerSeed`; the send is ONE `sessions.send` that starts a new
/// CHAT root:
///
/// - The SUBJECT is issue chips, OR one prompt chip (NEW-2: picked in the
///   `/` menu, sent as `promptId`); picking issues or a prompt REPLACES the
///   current subject and the agent row's recipient (exclusivity by swap, no
///   disabled controls). No subject = the text is the request. The agent row
///   (S-3, composer-home.json `agentRow`: `pickAgent` / `clearAgent` =
///   Temporary session) picks the RECIPIENT: EXP-1450 a pick keeps the issue
///   chips and drops only a prompt (`pickCases`).
/// - S-3 SEND TO AN AGENT: while `agentId` is set, `submit()` goes through
///   `sendToAgent` = `sessions.send({agentId, text, attachmentIds, issueIds})` into the
///   viewer's conversation with that agent and publishes `landedAgentId`
///   (the page opens that agent's chat and consumes it). The pick STAYS
///   after the send (the row never resets itself); the "+" hides its runner
///   and work rows meanwhile (`temporary` false).
/// - The free text is OPTIONAL with a subject and required without one
///   (`AgentComposerPrompt`). Images and files ride it as the steer embed
///   format, uploaded BEFORE the send to the team route, their ids sent
///   beside it.
/// - The machine pool (the Devices model's devices), the per-machine option
///   seeding (`LaunchOptionsState`) and the single-repository and issue-cap
///   guards live here. An agent message needs none of them: it runs on the
///   agent's own device and login.
/// - The database is the bus: the call answers with the new root's id, so
///   the page opens the chat at once (`landedRootId`); the device picks
///   the queued row up from its shape.
///
/// The pools (issues, boards, prompts, agents, pull requests) read LIVE off GRDB;
/// only the repo registry (tRPC) and the `@` vocabulary are fetched once.
@MainActor @Observable
final class AgentComposerModel {
    let teamId: String?
    private let accountId: String
    private let deps: AppDependencies
    /// The Devices tab's model — the composer's machine pool.
    let devicesModel: AgentsViewModel

    /// The draft: a one-block editor so `@` members, `#` issues and `:`
    /// emoji complete here exactly as they do in a comment (EXP-802).
    let draftEditor = IssueEditorModel()
    /// EXP-892 — the `#` menu's server half, held so its debounce outlives the
    /// keystroke that armed it.
    @ObservationIgnored private var issueRefAugmentor: IssueRefAugmentor?
    let launch = LaunchOptionsState()

    /// EXP-1450: the subject (issue chips or one prompt) and the agent
    /// row's recipient, apart from the launch options: no control re-inits
    /// it, an agent pick keeps the issue chips (`AgentComposerSubjectState`).
    private(set) var subjectState = AgentComposerSubjectState() {
        didSet {
            if subjectState.checked != oldValue.checked { rebuildIssueOptions() }
            if subjectState.agentId != oldValue.agentId {
                followChatTeams()
                observeAgentComputerUse()
            }
        }
    }
    /// Checked issue ids in pick order (the send's `issueIds` order).
    var checked: [String] { subjectState.checked }
    /// The picked prompt (NEW-2); nil = issues or a free request.
    var promptId: String? { subjectState.promptId }
    /// The agent row's picked agent (S-3); nil = Temporary session.
    var agentId: String? { subjectState.agentId }
    var pendingImages: [PendingSteerImage] = []
    /// Wave D: non-image files, uploaded beside the images and sent as
    /// `[<filename>](/api/attachments/<id>)` lines after the embeds.
    var pendingFiles: [PendingSteerFile] = []
    /// #EXP-2171: the + menu's explicit repository pick (nil = none yet).
    var repoPick: String?
    /// The repository the chat starts on (coding-readiness.json `chatRepo`):
    /// the pick, else the first issue's newest live PR's repository, else
    /// its board's default, else the team's only repository; `""` = none (a
    /// free request runs in a scratch dir, issues resolve on the server).
    /// Setting it = the pick.
    var chatRepoId: String {
        get {
            CodingReadiness.chatRepository(
                pick: repoPick, issue: onIssues ? firstIssueRepo : nil, teamRepositoryIds: repos.map(\.id)
            ) ?? ""
        }
        set { repoPick = newValue.isEmpty ? nil : newValue }
    }
    /// The explicitly picked machine (nil = the seed's / the default one).
    private(set) var deviceId: String?
    var sending = false
    /// EXP-1271 (feedback-states.json `starting`): from the Start press until
    /// `sessions.send` answers. The card shows the mark + "Starting on
    /// <device>" + the elapsed seconds; the draft stays put meanwhile, so a
    /// refusal leaves it ready to retry.
    private(set) var starting: Starting?

    struct Starting: Equatable {
        let deviceLabel: String
        let since: Date
    }

    /// The new chat root a send started — the page opens it while visible
    /// and consumes it.
    var landedRootId: String?
    /// NEW-3: the agent whose DM a send went into — the page opens it while
    /// visible and consumes it.
    var landedAgentId: String?
    /// The error toast still up, dismissed by the next send.
    private var errorToastId: UUID?
    /// #EXP-3045: what landed in which team, and the toast about the rest.
    @ObservationIgnored private(set) var uploads = UploadLedger<SteerImageMessage.File>()
    @ObservationIgnored private let uploadToast = UploadToast()

    /// The repo registry — one tRPC read; a free request and the `repo`
    /// inputs pick from it.
    private(set) var repos: [TeamRepo] = []
    /// EXP-836: the machine a ▶ seed REQUESTED — a one-shot preference that
    /// outranks the default machine while it is a candidate, explains itself
    /// when it is not (`deviceRequestNote`) and is retired by a human pick.
    private var preferredDeviceId: String?
    /// Whether the user has acted on this composer (picked, typed, attached,
    /// sent): the page rebuilds a PRISTINE composer with its original seed
    /// when the team resolves late, a touched one with an empty seed.
    private var touched = false
    /// The text a seed dropped into the draft — a draft that still equals
    /// it has not been typed in.
    private var seededDraft = ""

    /// The live pools, read off GRDB.
    private var issueRows: [IssueEntity] = []
    private var boardRows: [BoardEntity] = []
    private var promptRows: [PromptEntity] = []
    private var agentRows: [AgentDefinitionEntity] = []
    /// #EXP-1714: the synced teams' ids (`agentsInTeam`).
    private var syncedTeamIds: [String] = []
    /// #EXP-1715: the viewer's synced teams (the Teams pick's rows).
    /// #EXP-2782: the Assistant has no team pick (always every team).
    private var teamRows: [TeamEntity] = []
    /// The `@` vocabulary's two tables (#EXP-2094: filtered by the chat teams).
    @ObservationIgnored private var mentionUserRows: [UserEntity] = []
    @ObservationIgnored private var mentionMemberRows: [TeamMemberEntity] = []
    /// The chat teams the `#` resolvers and the `@` list were last pointed at.
    @ObservationIgnored private var wiredChatTeamIds: [String] = []
    /// #EXP-2109: the New chat page spans every team (a play button's page
    /// keeps its subject's): the agent row lists every team's agents, and a
    /// plain chat carries the Teams pick, the page's (`plain*`; its `teamId`
    /// = the first picked).
    var crossTeam = false
    var plainPicked: [String] = []
    var onPlainPick: ([String]) -> Void = { _ in }
    /// #EXP-2263 (scope-picker.json): the chat surface's recents and Home's
    /// resolved default (the scope pill's Suggested and its reason).
    var chatRecents: [ScopePicker.Entry] = []
    var scopeDefault: ScopePicker.Default?
    /// #EXP-2275: counts the live cues that moved the pick (the pill flashes
    /// until `scopeFlashUntil`, also on a pill a team change rebuilt).
    var scopeFlash = 0
    var scopeFlashUntil: Date?
    private var pullRequestRows: [StartPullRequestOption.Candidate] = []
    @ObservationIgnored private var openPulls: [PullRequestEntity] = []
    @ObservationIgnored private var pullLinks: [PullRequestIssueEntity] = []
    @ObservationIgnored private var poolTask: Task<Void, Never>?
    @ObservationIgnored private var issuesTask: Task<Void, Never>?
    @ObservationIgnored private var computerUseTask: Task<Void, Never>?
    @ObservationIgnored private var designTask: Task<Void, Never>?

    /// #EXP-2772 (design-systems.json `composerPick`): the team's design
    /// systems, default and repository overrides (synced), and the
    /// person's Design pick (nil = untouched: the default).
    private var designInputs = DesignSystemPick.Inputs()
    var designPicked: String?
    /// The + menu's Design row for a start on the chat's repository.
    var designPick: DesignSystemPick.Pick {
        designInputs.pick(repositoryId: chatRepoId.isEmpty ? nil : chatRepoId, picked: designPicked)
    }

    /// #FEED-316 (composer-menu.json `conditions.computerUsePick`): the
    /// Computer use toggle of a message to the picked agent, seeded from
    /// the viewer's conversation with it (none yet = off); nil = Temporary
    /// session (`launch` holds the run's pick).
    private(set) var agentComputerUse: AgentChatComputerUsePick?

    /// #FEED-316 (`conditions.computerUse`): the picked agent's OWN device
    /// (where its conversation runs) offers computer use.
    var agentComputerUseOffered: Bool {
        guard let agentId, let deviceId = agentRows.first(where: { $0.id == agentId })?.defaults.deviceId
        else { return false }
        return devicesModel.devices?.first { $0.deviceId == deviceId }?.canToggleComputerUse == true
    }

    // MARK: - #EXP-2696 the New composer's bottom row

    /// The New composer: the text's inline `#IDENT` chips are the issues a
    /// send carries (there is no subject headline).
    var inlineRefs = false

    /// #EXP-2696: the New composer's runner pick for a message to the picked
    /// agent (the conversation's from that turn on; nil = as it is).
    var agentModel: String?
    var agentEffort: String?

    /// The text's `#IDENT` refs that name a synced issue become the send's
    /// issues (at most `maxIssues`, in text order).
    private func syncInlineIssues() {
        guard inlineRefs else { return }
        let byIdentifier = Dictionary(
            issueRows.compactMap { row in row.identifier.map { ($0.uppercased(), row.id) } },
            uniquingKeysWith: { first, _ in first }
        )
        let ids = ScopePicker.textCues(draftText).issueRefs.compactMap { byIdentifier[$0.uppercased()] }
        subjectState.setInlineIssues(Array(ids.prefix(Self.maxIssues)))
    }

    /// The picked agent's definition (nil = Temporary session).
    var pickedAgent: AgentDefinitionEntity? {
        agentId.flatMap { id in agentRows.first { $0.id == id } }
    }

    /// The viewer's synced teams in sidebar order (the team filter's rows).
    var syncedTeams: [TeamEntity] { TeamGroups.ordered(teamRows) }

    /// The picked agent's OWN device (its definition's), read-only.
    var agentDevice: SteerDevice? {
        guard let deviceId = pickedAgent?.defaults.deviceId else { return nil }
        return devicesModel.devices?.first { $0.deviceId == deviceId }
    }

    /// The picked agent's login on its device (`AgentSettings.agentAccountValue`).
    var agentAccount: AccountOption? {
        guard let agent = pickedAgent else { return nil }
        return AgentSettings.agentAccountValue(
            options: AgentSettingsDraft.accountOptions(on: agentDevice).filter { !$0.id.isEmpty },
            account: agent.defaults.account,
            cli: agent.defaults.cli
        )
    }

    func setAgentComputerUse(_ on: Bool) {
        agentComputerUse?.picked = on
    }

    /// The picked agent's conversation's `computer_use`, live: a new agent
    /// = a fresh pick, a synced change reseeds it.
    private func observeAgentComputerUse() {
        computerUseTask?.cancel()
        computerUseTask = nil
        guard let agentId else { agentComputerUse = nil; return }
        agentComputerUse = AgentChatComputerUsePick(agentId: agentId, seed: false)
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let me = self.me
        let observation = ValueObservation.tracking { db in
            me.flatMap { try? SessionQueries.conversation(db: db, agentId: agentId, userId: $0)?.computerUse } ?? false
        }.removeDuplicates()
        computerUseTask = Task { [weak self] in
            do {
                for try await seed in observation.values(in: pool) {
                    guard let self, self.agentComputerUse?.agentId == agentId else { return }
                    self.agentComputerUse?.reseed(seed)
                }
            } catch {}
        }
    }

    /// At most this many issues per chat (contract `sessionsSend.maxIssues`).
    static let maxIssues = DomainContract.sessionsSendMaxIssues

    init(
        teamId: String?,
        accountId: String,
        deps: AppDependencies,
        devicesModel: AgentsViewModel,
        seed: AgentComposerSeed
    ) {
        self.teamId = teamId
        self.accountId = accountId
        self.deps = deps
        self.devicesModel = devicesModel
        apply(seed)
        configureDraftEditor()
    }

    // MARK: - Seed

    /// The preselection a play button handed over. A prompt wins over
    /// `issues`; text lands only in an EMPTY draft; a device seed is a
    /// PREFERENCE (sticky until the user picks).
    func apply(_ seed: AgentComposerSeed) {
        subjectState.seed(issueIds: seed.effectiveIssueIds, promptId: seed.promptId)
        if let deviceId = seed.deviceId {
            preferredDeviceId = deviceId
        }
        if let repositoryId = seed.repositoryId { repoPick = repositoryId }
        if let text = seed.text, !text.isEmpty, draftText.isEmpty {
            draftText = text
            seededDraft = text
        }
    }

    /// Nothing picked, typed, attached or sent since the seed was applied.
    var isPristine: Bool {
        !touched && pendingImages.isEmpty && pendingFiles.isEmpty && draftText == seededDraft
    }

    /// A send is on the wire (the uploads, the request): the page keeps this
    /// composer through a team change ONLY for that window and rebinds once
    /// it ends.
    var isStartInFlight: Bool {
        sending
    }

    /// The page is letting this composer go for another team's.
    func release() {
        poolTask?.cancel()
        poolTask = nil
        issuesTask?.cancel()
        issuesTask = nil
        computerUseTask?.cancel()
        computerUseTask = nil
        designTask?.cancel()
        designTask = nil
        dismissErrorToast()
    }

    /// The text and the attachments of the composer this one replaces (a
    /// team change under a draft in progress): what is not bound to a team.
    /// The subject, the inputs and the repo pick were the old team's and
    /// stay behind; an upload counts for its own team only (`uploads`).
    /// EXP-1450: a composer built before ANY team resolved had no team to
    /// leave behind: its subject (a play button's issues) comes along.
    /// #EXP-2275: `keepPicks` = a live cue moved the team: the picked
    /// device and repository stay (they may be the cue).
    func carryDraft(from previous: AgentComposerModel, keepPicks: Bool = false) {
        if previous.teamId == nil { subjectState = previous.subjectState }
        // The account's agents are every team's: known until the pools load.
        agentRows = previous.agentRows
        syncedTeamIds = previous.syncedTeamIds
        teamRows = previous.teamRows
        if keepPicks {
            if let id = previous.deviceId { selectDevice(id) }
            repoPick = previous.repoPick
        }
        draftText = previous.draftText
        pendingImages = previous.pendingImages
        pendingFiles = previous.pendingFiles
        uploads = previous.uploads
        landedRootId = previous.landedRootId
        landedAgentId = previous.landedAgentId
        touched = true
    }

    /// Files from elsewhere (a composer on another server, a saved draft),
    /// behind the strip's own; `uploads` = what of them landed already.
    func takeAttachments(
        images: [PendingSteerImage], files: [PendingSteerFile], uploads known: UploadLedger<SteerImageMessage.File>? = nil
    ) {
        if let known, known !== uploads {
            known.adopt(uploads)
            uploads = known
        }
        pendingImages += images
        pendingFiles += files
    }

    /// A saved draft's file, back from its id: nothing uploads it again
    /// unless the send goes into another team.
    func restoreAttachment(id: String, _ file: DownloadedAttachment) {
        let pick: UUID
        if AttachmentFiles.isInlineImage(contentType: file.contentType) {
            let image = PendingSteerImage(data: file.data, filename: file.filename, contentType: file.contentType)
            pick = image.id
            record(id: id, name: file.filename, pick: pick)
            pendingImages.append(image)
        } else {
            let other = PendingSteerFile(data: file.data, filename: file.filename, contentType: file.contentType)
            pick = other.id
            record(id: id, name: file.filename, pick: pick)
            pendingFiles.append(other)
        }
    }

    private func record(id: String, name: String, pick: UUID) {
        uploads.record(.init(id: id, name: name), for: pick.uuidString, in: UploadTeams.team(of: id) ?? "")
    }

    /// The strip's picks, images first.
    var stripIds: [UUID] { pendingImages.map(\.id) + pendingFiles.map(\.id) }

    /// The ids a saved draft names for the strip.
    var landedIds: [String] { stripIds.compactMap { uploads.uploaded($0.uuidString)?.id } }

    /// The strip's picks that are on no server yet.
    var unsavedIds: [UUID] { stripIds.filter { uploads.uploaded($0.uuidString) == nil } }

    /// composer-draft.json: picks upload before the send, so the draft can
    /// name them. Each is tried; answers the ones that failed.
    func uploadEarly(_ ids: [UUID], teamId: String) async -> [(id: UUID, failure: UploadFailure)] {
        var failed: [(id: UUID, failure: UploadFailure)] = []
        for id in ids where stripIds.contains(id) && uploads.uploaded(id.uuidString) == nil {
            failed += await upload(id, teamId: teamId).map { (id, $0) }
        }
        return failed
    }

    /// The picks that are on no server yet, as failures of one reason.
    func unsaved(reason: String) -> [UploadFailure] {
        let open = Set(unsavedIds)
        return pendingImages.filter { open.contains($0.id) }.map { UploadFailure(name: $0.filename, reason: reason) }
            + pendingFiles.filter { open.contains($0.id) }.map { UploadFailure(name: $0.filename, reason: reason) }
    }

    private func upload(_ id: UUID, teamId: String) async -> [UploadFailure] {
        let image = pendingImages.first { $0.id == id }
        let file = pendingFiles.first { $0.id == id }
        guard let data = image?.data ?? file?.data, let name = image?.filename ?? file?.filename,
              let type = image?.contentType ?? file?.contentType else { return [] }
        let api = deps.attachmentsApi
        let accountId = accountId
        return await uploads.upload([.init(id: id.uuidString, name: name)], to: teamId, reason: { $0.userFacingMessage }) { _ in
            let uploaded = try await api.uploadTeamSessionImage(
                accountId: accountId, teamId: teamId, data: data, filename: name, contentType: type
            )
            UploadTeams.remember(uploaded.id, teamId: teamId)
            return SteerImageMessage.File(id: uploaded.id, name: uploaded.filename)
        }
    }

    func showUploadFailures(_ failures: [UploadFailure], retry: @escaping @MainActor @Sendable () -> Void) {
        uploadToast.show(failures, retry: retry)
    }

    // MARK: - Load

    func load() async {
        observePools()
        observeDesignSystems()
        if agentComputerUse?.agentId != agentId || computerUseTask == nil { observeAgentComputerUse() }
        guard let teamId else { return }
        repos = (try? await deps.repositoriesApi.list(accountId: accountId, teamId: teamId)) ?? []
        await loadMentionMembers(teamId: teamId)
    }

    /// Issues, boards, prompts, agents and the open pull requests (with
    /// their linked issues' identifiers), every pool live. #ERR-26: the issues
    /// are the account's ONE shared read (whole rows: the picker ranks
    /// descriptions), never a copy of their own.
    private func observePools() {
        guard poolTask == nil, let pool = try? deps.db.pool(forAccountId: accountId),
              let reads = try? deps.db.sharedReads(forAccountId: accountId) else { return }
        let observation = ValueObservation.tracking { db in
            let boards = try BoardEntity.fetchAll(db)
            // NEW-2: the saved prompts and the agent definitions.
            let prompts = try PromptEntity.fetchAll(db)
            let agents = try AgentDefinitionEntity.fetchAll(db)
            let teams = try TeamEntity.fetchAll(db)
            let pulls = try PullRequestEntity
                .filter(Column("state") == DomainContract.prStateOpen)
                .fetchAll(db)
            let links = try PullRequestIssueEntity.fetchAll(db)
            return (boards, prompts, (agents, teams), pulls, links)
        }
        poolTask = Task { [weak self] in
            do {
                for try await (boards, prompts, agents, pulls, links) in observation.values(in: pool) {
                    guard let self else { return }
                    self.boardRows = boards
                    self.rebuildIssueOptions()
                    self.promptRows = prompts
                    self.agentRows = agents.0
                    self.syncedTeamIds = agents.1.map(\.id)
                    self.teamRows = agents.1
                    self.followChatTeams()
                    self.openPulls = pulls
                    self.pullLinks = links
                    self.rebuildPullRequestRows()
                }
            } catch {}
        }
        let issues = reads.issues.values()
        issuesTask = Task { [weak self] in
            for await issues in issues {
                guard let self else { return }
                self.issueRows = issues
                self.rebuildIssueOptions()
                self.rebuildPullRequestRows()
            }
        }
    }

    /// #EXP-2772: the team's Design pick inputs, live.
    private func observeDesignSystems() {
        guard designTask == nil, let teamId, let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let observation = ValueObservation.tracking { db in
            try DesignSystemQueries.pickInputs(db, teamId: teamId)
        }.removeDuplicates()
        designTask = Task { [weak self] in
            do {
                for try await inputs in observation.values(in: pool) {
                    guard let self else { return }
                    self.designInputs = inputs
                }
            } catch {}
        }
    }

    private func rebuildPullRequestRows() {
        let identifierById = Dictionary(
            issueRows.map { ($0.id, $0.identifier ?? "") }, uniquingKeysWith: { a, _ in a }
        )
        let linked = Dictionary(grouping: pullLinks, by: \.pullRequestId)
        pullRequestRows = openPulls.map { pull in
            StartPullRequestOption.Candidate(
                id: pull.id,
                teamId: pull.teamId,
                number: pull.number,
                state: pull.state,
                identifiers: (linked[pull.id] ?? []).compactMap { identifierById[$0.issueId] }
            )
        }
    }

    // MARK: - Draft

    var draftText: String {
        get { draftEditor.plainText }
        set { draftEditor.setPlainText(newValue) }
    }

    var trimmedDraft: String {
        draftText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Point the draft editor's typeaheads at this team: `#` refs resolve
    /// through the `.team` scope (there is no issue or board to derive one
    /// from), `:` emoji need nothing scoped — the same wiring the steer
    /// composer does (EXP-802).
    private func configureDraftEditor() {
        // #EXP-2696: the New composer before its team resolved: the chat
        // teams' first, so `#` works from the first keystroke.
        guard let teamId = teamId ?? chatTeamIds.first else { return }
        // #EXP-2094: addressed to my Assistant, the chat teams.
        let teamIds = chatTeamIds
        wiredChatTeamIds = teamIds
        let scope: IssueRefLookup.Scope = teamIds == [teamId] || teamIds.isEmpty ? .team(id: teamId) : .teams(ids: teamIds)
        let database = deps.db
        let account = accountId
        draftEditor.issueRefResolver = { identifier in
            IssueRefChipCache.chip(identifier, scope: scope, db: database, accountId: account)?
                .issueId
        }
        draftEditor.issueRefTitleResolver = { identifier in
            IssueRefChipCache.chip(identifier, scope: scope, db: database, accountId: account)?
                .title
        }
        draftEditor.issueRefStatusResolver = { identifier in
            IssueRefChipCache.statusInfo(
                identifier, scope: scope, db: database, accountId: account)
        }
        // EXP-892: the locally ranked rows render instantly; a debounced
        // `issues.search` splices the server's full-text hits in behind them.
        let augmentor = IssueRefAugmentor(
            scope: scope,
            db: database,
            accountId: account,
            issuesApi: deps.issuesApi
        )
        issueRefAugmentor = augmentor
        augmentor.attach(to: draftEditor)
        EmojiCatalog.shared.preload()
        draftEditor.emojiSearch = { query in
            EmojiCatalog.shared.search(query, limit: EmojiCatalog.typeaheadLimit)
        }
        draftEditor.onEmojiInserted = { record in
            EmojiPreferences().recordRecent(record.unicode)
        }
    }

    /// The `@` vocabulary is membership (EXP-487): one read of the two synced
    /// tables — both whole and small.
    private func loadMentionMembers(teamId: String) async {
        guard let pool = try? deps.db.pool(forAccountId: accountId) else { return }
        let rows = try? await pool.read { db -> ([UserEntity], [TeamMemberEntity]) in
            (try UserEntity.fetchAll(db), try TeamMemberEntity.fetchAll(db))
        }
        guard let (users, members) = rows else { return }
        mentionUserRows = users
        mentionMemberRows = members
        rebuildMentionMembers()
    }

    /// EXP-487: membership is what an `@` may name. #EXP-2094: the members
    /// of the chat teams, one row per person; #EXP-2095: in the one order.
    private func rebuildMentionMembers() {
        let teamIds = Set(chatTeamIds)
        let memberIds = Set(mentionMemberRows.filter { teamIds.contains($0.teamId) }.map(\.userId))
        draftEditor.mentionMembers = AgentSettings.chatMembers(mentionUserRows.filter { memberIds.contains($0.id) })
            .map { MentionMember(name: $0.name ?? $0.email, email: $0.email) }
    }

    /// #EXP-2094 (agent-settings.json `assistant.chatTeams`, THE HOME LAUNCH
    /// COMPOSER): the teams the `#` issues, `@` members, `/` prompts and the
    /// "+" issue search read: addressed to my Assistant, every synced team
    /// (#EXP-2782: the Assistant has no team scope); else this composer's
    /// team.
    var chatTeamIds: [String] {
        AgentSettings.homeComposerTeams(
            toMyAssistant: toMyAssistant,
            teamId: teamId,
            syncedTeamIds: TeamGroups.ordered(teamRows).map(\.id),
            pickedTeamIds: nil
        )
    }

    /// The agent row picks the viewer's OWN Assistant.
    var toMyAssistant: Bool {
        agentId.flatMap { id in agentRows.first { $0.id == id } }
            .map { AgentSettings.isMyAssistant($0, me: me) } ?? false
    }

    /// The signed-in user on this composer's account (#EXP-2782: no active
    /// account; a composer works in the account it was opened for).
    private var me: String? { deps.auth.userId(forAccountId: accountId) }

    /// Re-point the `#` resolvers and the `@` list when the chat teams move
    /// (the agent row's pick, the Teams pick, the synced teams).
    private func followChatTeams() {
        guard chatTeamIds != wiredChatTeamIds else { return }
        draftEditor.issueRefSearch = nil
        configureDraftEditor()
        rebuildMentionMembers()
    }

    // MARK: - Pools

    /// Every issue the composer can put on a chat. The checked ids are
    /// exempt from the issue-level checks: a seeded issue must stay on offer.
    /// EXP-1358: built once per pool emission or `checked` change — it was a
    /// computed property every keystroke's readers (`canSubmit`, `subject`,
    /// `placeholder`, …) rebuilt from every synced issue, about ten times.
    private(set) var issues: [IssueOption] = []

    private func rebuildIssueOptions() {
        issues = IssueOption.build(issues: issueRows, boards: boardRows, teamId: teamId, exempt: Set(checked))
    }

    /// The `/` menu's pool: the team's saved prompts, sortOrder-then-name
    /// like the server list.
    /// #EXP-2094: addressed to my Assistant, the chat teams' prompts, team
    /// by team.
    var prompts: [PromptEntity] {
        chatTeamIds.flatMap { teamId in
            promptRows
                .filter { $0.teamId == teamId }
                .sorted { ($0.sortOrder, $0.name) < ($1.sortOrder, $1.name) }
        }
    }

    /// The team's agents in their order (`SessionQueries.agents`: sortOrder,
    /// then name) — what `agentId` must name. #EXP-1714: plus the viewer's
    /// global Assistant (`agentsInTeam`).
    var agents: [AgentDefinitionEntity] {
        if crossTeam {
            // Every team's agents and the viewer's ONE Assistant (the global
            // one first: its personal team never syncs).
            let me = self.me
            let mine = agentRows.filter { AgentSettings.isMyAssistant($0, me: me) }
            let assistant = mine.first { !syncedTeamIds.contains($0.teamId) } ?? mine.first
            return (assistant.map { [$0] } ?? []) + agentRows
                .filter { !$0.isAssistant && syncedTeamIds.contains($0.teamId) }
                .sorted { ($0.sortOrder, $0.name) < ($1.sortOrder, $1.name) }
        }
        guard let teamId else { return [] }
        return AgentSettings.agentsInTeam(
            agentRows.sorted { ($0.sortOrder, $0.name) < ($1.sortOrder, $1.name) },
            teamId: teamId, teamIds: syncedTeamIds, me: me
        )
    }

    /// #EXP-2109 (composer-menu.json `teamsPick`): Home's plain chat pick
    /// (its own team leads, at least one); nil while the agent row picks an
    /// agent (#EXP-2782: the Assistant has NO teams pick and its sends never
    /// carry `scopeTeamIds`; a team agent's has none either).
    var teamsPick: ComposerTeamsBinding? {
        guard crossTeam, agentId == nil else { return nil }
        return ComposerTeamsBinding(
            owner: .home,
            teams: ComposerTeamsBinding.teams(teamRows),
            picked: plainPicked,
            // #EXP-2263: Home's pick is ONE primary team (the scope pill).
            onChange: { [weak self] next in self?.onPlainPick(next ?? []) }
        )
    }

    /// The `/` menu over the draft: the team's prompts alone (no session
    /// yet, so no builtins).
    var slashPrompts: [SlashPrompt] {
        SlashCommands.promptMatches(
            draft: draftText,
            prompts: prompts.map { SlashPrompt(id: $0.id, name: $0.name, icon: $0.icon) }
        )
    }

    /// The team's boards, sortOrder-then-name — the `board` inputs pick from
    /// them.
    var boards: [BoardEntity] {
        guard let teamId else { return [] }
        return boardRows
            .filter { $0.teamId == teamId }
            .sorted { ($0.sortOrder ?? 0, $0.name) < ($1.sortOrder ?? 0, $1.name) }
    }

    /// The team's OPEN pull requests — the options a `pr` input picks from.
    var pullRequests: [StartPullRequestOption] {
        guard let teamId else { return [] }
        return StartPullRequestOption.build(from: pullRequestRows, teamId: teamId)
    }

    // MARK: - Subject

    /// Checked ids that are actually in the pool. A stray (an id whose row
    /// has not synced, or is not eligible) is never shown, counted,
    /// validated or submitted.
    var effectiveChecked: [String] {
        let pool = Set(issues.map(\.id))
        return checked.filter { pool.contains($0) }
    }

    var checkedOptions: [IssueOption] {
        let byId = Dictionary(issues.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        return effectiveChecked.compactMap { byId[$0] }
    }

    /// The agents are in (the viewer always has the Assistant).
    var agentsLoaded: Bool { !agentRows.isEmpty }

    var selectedPrompt: PromptEntity? {
        guard let promptId else { return nil }
        return prompts.first(where: { $0.id == promptId })
    }

    var selectedAgent: AgentDefinitionEntity? {
        guard let agentId else { return nil }
        return agents.first(where: { $0.id == agentId })
    }

    /// EXP-1450: issue chips stay the subject (headline + chips) with an
    /// agent picked; `.agent` = an agent picked over no subject.
    var subject: AgentComposerPrompt.Subject {
        if promptId != nil { return .prompt }
        let count = effectiveChecked.count
        if count > 0 { return .issues(count: count) }
        return agentId != nil ? .agent : .none
    }

    var submitTitle: String {
        AgentComposerPrompt.submitTitle(for: agentId != nil ? .agent : subject)
    }

    /// EXP-1038: the headline verb over the composer ("Implement"; a prompt's
    /// or an agent's chip is the headline itself), the contract's copy ×4.
    var headline: String {
        AgentComposerPrompt.headline(for: subject)
    }

    /// The field's prompt per subject: Home asks what to build
    /// (composer-home.json `placeholder`); any subject asks for what is
    /// optional next to it.
    var placeholder: String {
        // S-3: an agent picked on the agent row is no subject chip: the card
        // keeps the home placeholder (composer-home.json `placeholder`).
        if agentId != nil || subject == AgentComposerPrompt.Subject.none {
            return HomeGreeting.placeholder
        }
        return AgentComposerPrompt.placeholder(for: subject)
    }

    func isChecked(_ id: String) -> Bool {
        checked.contains(id)
    }

    /// Check or uncheck an issue. Picking an issue REPLACES a prompt or the
    /// agent row's recipient (exclusivity by swap).
    func toggleIssue(_ id: String) {
        touched = true
        subjectState.toggleIssue(id)
    }

    /// NEW-2: the `/` menu's pick — the prompt becomes the subject, REPLACING
    /// the issue chips or an agent.
    func pickPrompt(_ id: String) {
        touched = true
        subjectState.pickPrompt(id)
    }

    func clearPrompt() {
        touched = true
        subjectState.clearPrompt()
    }

    /// S-3: the agent row's pick — the send goes to that agent
    /// (`sendToAgent`). EXP-1450 (`agentRow.pickCases`): the issue chips
    /// STAY (forwarded as `issueIds`); only a prompt goes.
    func pickAgent(_ id: String) {
        touched = true
        subjectState.pickAgent(id)
    }

    /// S-3: the agent row's Temporary session — today's launch on the same
    /// subject.
    func clearAgent() {
        touched = true
        subjectState.clearAgent()
    }

    // MARK: - Devices

    /// The machines a session can be sent to — online with a runnable agent
    /// (EXP-672; EXP-409 drops machines whose every agent is signed out).
    /// #EXP-2473: a cloud device by `devicePresence(...).pickable` (a
    /// suspended, creating or resetting one is a target: the send wakes it).
    var candidateDevices: [SteerDevice] {
        (devicesModel.devices ?? []).filter { devicesModel.presence($0).pickable && $0.hasRunnableAgent }
    }

    /// THE device picker's rows: a cloud device that is not running says
    /// its state badge's label (e.g. `Suspended`), never Offline.
    var candidatePickerRows: [DevicePickerDevice] {
        candidateDevices.map { device in
            let base = DevicePickerDevice(device)
            guard let badge = devicesModel.presence(device).badge else { return base }
            return DevicePickerDevice(
                id: base.id, name: base.name, icon: base.icon, description: badge.label,
                disabled: base.disabled, section: base.section, checked: base.checked, tag: base.tag
            )
        }
    }

    /// The machine a send runs on. new-composer.json #EXP-2974: a PICKED
    /// device is this one or none, never another; only while nothing was
    /// picked does the request, the default machine or the first one stand in.
    var device: SteerDevice? {
        if let deviceId { return candidateDevices.first { $0.deviceId == deviceId } }
        if let preferredDeviceId,
           let match = candidateDevices.first(where: { $0.deviceId == preferredDeviceId }) {
            return match
        }
        // EXP-622: the caller's default machine, when it is still a candidate.
        if let match = candidateDevices.first(where: \.isDefaultDevice) {
            return match
        }
        return candidateDevices.first
    }

    func selectDevice(_ id: String) {
        let switched = id != launch.lastSeededDeviceId
        touched = true
        deviceId = id
        // EXP-836: a human pick retires the seed's REQUEST — a one-shot
        // preference never reasserts itself over a choice.
        preferredDeviceId = nil
        // Not here now (offline, still loading): `reconcileDevice` seeds it
        // once it is.
        guard let device else { return }
        // The newly selected desktop may not run the chosen agent; a
        // DIFFERENT machine brings its own coding defaults (EXP-437).
        launch.clampAgent(to: device)
        if switched { launch.seed(from: device) }
    }

    /// After anything that can implicitly re-resolve `device` (a heartbeat
    /// dropping the picked machine, the pool arriving): the view calls this
    /// on every change of the resolved id.
    /// #EXP-2974: a picked machine that is gone keeps its options for when it
    /// is back.
    func reconcileDevice() {
        if deviceId != nil, device == nil { return }
        launch.reconcile(device: device)
    }

    /// EXP-872: ONE pick for agent + login — the account carries its agent.
    func selectAccount(_ option: AccountOption) {
        touched = true
        launch.selectAccount(option, device: device)
    }

    /// EXP-773: the picked agent is outside the picked machine's reported
    /// ACP set — nothing can start there.
    var agentNotReady: Bool {
        device?.agentNotReady(launch.agent) == true
    }

    /// EXP-1196/1219: when the picked agent cannot start on the picked
    /// machine, that machine's failing doctor ROW — rendered under the
    /// composer with its action. Nil when the machine reports no doctor or
    /// the report names no failure. EXP-1375: a machine that CAN start but
    /// is low on disk shows its disk row instead (a warning, never a block).
    var notReadyRow: DeviceReadiness.Row? {
        // A picked agent's chat runs on the agent's own device and login.
        guard agentId == nil, let device, let doctor = device.doctor else { return nil }
        guard agentNotReady else { return DeviceReadiness.warningRow(doctor, remote: true) }
        return DeviceReadiness.failingRow(
            doctor, agent: launch.agent, remote: true
        )
    }

    /// The "nothing to start on" hint.
    var noDeviceNote: String {
        LaunchVocabulary.noDeviceNote(agent: launch.agent, devices: devicesModel.devices ?? [])
    }

    /// EXP-836: why the machine a ▶ seed NAMED is not the one this session
    /// would land on; nil once the request settled (or there never was one)
    /// and while the devices shape is still hydrating.
    var deviceRequestNote: String? {
        LaunchDeviceRequest.note(
            requested: preferredDeviceId,
            resolved: device?.deviceId,
            devices: devicesModel.devices
        )
    }

    // MARK: - Gates

    private var checkedRepoIds: Set<String> {
        Set(checkedOptions.compactMap(\.repositoryId))
    }

    /// `chatRepo`'s issue input: the FIRST checked issue's live PRs (newest
    /// first) and its board's default.
    private var firstIssueRepo: CodingReadiness.ChatRepoIssue? {
        guard let first = checkedOptions.first else { return nil }
        let prIds = Set(pullLinks.filter { $0.issueId == first.id }.map(\.pullRequestId))
        let live = openPulls
            .filter { prIds.contains($0.id) }
            .sorted { $0.createdAt > $1.createdAt }
            .map(\.repositoryId)
        return CodingReadiness.ChatRepoIssue(livePrRepositoryIds: live, boardRepositoryId: first.repositoryId)
    }

    private var onIssues: Bool {
        if case .issues = subject { return true }
        return false
    }

    /// #EXP-2171: the checked issues default to different repositories:
    /// the + menu's pick decides (a start asks for one until then).
    var spansRepos: Bool { checkedRepoIds.count > 1 }
    /// #EXP-2746: a phone's local agent runs on no repository, so it never
    /// asks for one.
    var multiRepo: Bool { spansRepos && repoPick == nil && !launch.isLocal }
    static let spansReposNote = "These issues default to different repositories. Pick one in +."
    var overCap: Bool { effectiveChecked.count > Self.maxIssues }

    /// The reason the composer cannot start right now, worded for the
    /// caption under the options — nil when it can, or when the only thing
    /// missing is the message itself (the disabled button says that).
    var blocker: String? {
        guard teamId != nil else { return "Pick a team first." }
        // NEW-3: a DM runs on the agent's own device and login — no machine
        // of the caller's is involved.
        if agentId != nil {
            if selectedAgent == nil { return "That agent is not available on this team." }
            if multiRepo { return Self.spansReposNote }
            if overCap { return "At most \(Self.maxIssues) issues per session." }
            if !AgentComposerPrompt.withinLimit(draftText) {
                return "The message is too long (\(AgentComposerPrompt.maxLength) characters at most)."
            }
            return nil
        }
        // The pool is still resolving (the devices shape's first snapshot):
        // no verdict yet, so no "no desktop" note either.
        guard device != nil else { return devicesModel.devices == nil ? nil : noDeviceNote }
        if let note = LaunchVocabulary.notReadyNote(device: device, agent: launch.agent) {
            return note
        }
        // A seeded prompt that never synced, or belongs to another team.
        if promptId != nil, selectedPrompt == nil {
            return "That prompt is not available on this team."
        }
        if multiRepo { return Self.spansReposNote }
        if overCap { return "At most \(Self.maxIssues) issues per session." }
        if !AgentComposerPrompt.withinLimit(draftText) {
            return "The message is too long (\(AgentComposerPrompt.maxLength) characters at most)."
        }
        return nil
    }

    /// A free request and an agent message need text or an attachment; an
    /// issue or prompt subject never does (EXP-1450: issue chips forwarded
    /// to a picked agent included).
    private var messageMissing: Bool {
        let bare = trimmedDraft.isEmpty && pendingImages.isEmpty && pendingFiles.isEmpty
        switch subject {
        case .none, .agent: return bare
        case .issues, .prompt: return false
        }
    }

    var canSubmit: Bool {
        guard blocker == nil, !sending, !messageMissing else { return false }
        if agentId != nil { return selectedAgent != nil }
        switch subject {
        case .agent: return selectedAgent != nil
        case .none: return device != nil
        case .issues: return device != nil && !effectiveChecked.isEmpty
        case .prompt: return device != nil && selectedPrompt != nil
        }
    }

    // MARK: - Submit

    /// Upload the pending attachments (`uploadPending`: a retry never uploads
    /// the same file twice), then ONE `sessions.send` for a new chat root. On success
    /// the page opens the chat and `ComposerSend` decides what the field
    /// keeps (EXP-1537: text typed while the send was out stays, only the
    /// sent picks leave); on failure the draft, the chips and the strip stay
    /// as they are now and a toast offers Retry. The send runs on a Task the
    /// model holds (it outlives the page), so backing out never cancels it.
    func submit() {
        syncInlineIssues()
        guard canSubmit, let teamId else { return }
        let messagedAgentId = agentId
        // The machine Send saw: one that drops during the uploads never
        // hands the message to another (#EXP-2974).
        let target = messagedAgentId == nil ? device : nil
        guard messagedAgentId != nil || target != nil else { return }
        sending = true
        touched = true
        dismissErrorToast()
        // A DM never starts on one of the caller's machines: no starting row.
        if let target {
            starting = Starting(deviceLabel: LaunchVocabulary.deviceName(target), since: Date())
        }
        // EXP-1537: what Send saw (the UNTRIMMED text, the picks); the
        // field stays editable while the send is out.
        let sentText = draftText
        // #EXP-1714: a message to an agent uploads through the AGENT's team
        // (the global Assistant's personal one); the pools stay this team's.
        let uploadTeamId = messagedAgentId.flatMap { id in agentRows.first { $0.id == id }?.teamId } ?? teamId
        Task {
            defer {
                sending = false
                starting = nil
            }
            guard let up = await uploadPending(teamId: uploadTeamId, retry: { [weak self] in self?.submit() }) else { return }
            let sent = ComposerSend.Content(
                text: sentText,
                attachments: up.picks
            )
            let attachmentIds = up.imageIds + up.files.map(\.id)
            let text = AgentComposerPrompt.build(
                text: sentText,
                attachmentIds: up.imageIds,
                files: up.files
            )
            if let messagedAgentId {
                await sendToAgent(
                    messagedAgentId, text: text, attachmentIds: attachmentIds,
                    issueIds: effectiveChecked,
                    // #EXP-2696: inline chips already stand in the text.
                    identifiers: inlineRefs ? [] : checkedOptions.compactMap(\.identifier), sent: sent
                )
                return
            }
            guard let target else { return }
            do {
                let result = try await deps.sessionsApi.send(
                    accountId: accountId,
                    sendInput(teamId: teamId, deviceId: target.deviceId, text: text, attachmentIds: attachmentIds)
                )
                settleDraft(sent: sent)
                // #EXP-2263: a chat sent = the chat surface's recent pick.
                chatRecents = ScopeRecents.record(
                    ScopePicker.Entry(teamId: teamId), accountId: accountId, surface: .chat
                )
                landedRootId = result.sessionId
            } catch {
                failed(verb: "start", thing: "the session", error)
            }
        }
    }

    /// S-3 (composer-home.json `agentRow`): the message goes into the
    /// viewer's conversation with the picked agent —
    /// `sessions.send({agentId, text, attachmentIds, issueIds})`, opened on
    /// first use server-side (EXP-1450: the issue chips forward onto it) —
    /// and `landedAgentId` tells the page to open that chat. The draft
    /// settles (`settleDraft`); the agent pick stays. EXP-1686: the refs lead
    /// the text (`agentForwardText`), so the sealer seals them with it.
    private func sendToAgent(
        _ agentId: String, text: String?, attachmentIds: [String], issueIds: [String], identifiers: [String],
        sent: ComposerSend.Content
    ) async {
        do {
            _ = try await deps.sessionsApi.send(
                accountId: accountId,
                SessionBrief.agentForwardInput(
                    agentId: agentId,
                    text: text,
                    attachmentIds: attachmentIds,
                    issueIds: issueIds,
                    identifiers: identifiers,
                    // #EXP-2782: an agent's turn never carries `scopeTeamIds`
                    // (the Assistant works in every team).
                    // #FEED-316: the turn's Computer use, where it differs.
                    computerUse: agentComputerUse?.outgoing(offered: agentComputerUseOffered),
                    // #EXP-2696: the model / effort picked for this turn on.
                    model: agentModel,
                    effort: agentEffort
                )
            )
            if agentComputerUse?.agentId == agentId { agentComputerUse?.sent() }
            settleDraft(sent: sent)
            landedAgentId = agentId
        } catch {
            failed(verb: "send", thing: "the message", error)
        }
    }

    /// The new chat root this draft starts.
    private func sendInput(
        teamId: String, deviceId: String, text: String?, attachmentIds: [String]
    ) -> SessionsSendInput {
        let attachments = attachmentIds.isEmpty ? nil : attachmentIds
        // #EXP-2746 (composer-menu.json `repositories`): a phone's local
        // agent runs on no repository.
        let local = launch.isLocal
        let chatRepo: String? = chatRepoId.isEmpty || local ? nil : chatRepoId
        // #EXP-2109: the OTHER picked teams; none = its own team only.
        let scope = crossTeam ? plainPicked.filter { $0 != teamId } : []
        let scopeTeamIds = scope.isEmpty ? nil : scope
        var options = launch.buildOptions()
        // #EXP-2772: only a Design pick that differs from the default rides
        // out (never a phone's local agent).
        options.designSystemPick = local ? nil : designPick.send
        switch subject {
        case .none:
            return .newChat(
                teamId: teamId,
                deviceId: deviceId,
                options: options,
                text: text,
                attachmentIds: attachments,
                repositoryId: chatRepo,
                scopeTeamIds: scopeTeamIds
            )
        case .issues:
            return .newChat(
                teamId: teamId,
                deviceId: deviceId,
                options: options,
                text: text,
                attachmentIds: attachments,
                issueIds: effectiveChecked,
                // #EXP-2171: only a spanning selection names its pick; else the
                // server resolves it from the first issue (`chatRepo`).
                repositoryId: spansRepos && !local ? repoPick : nil,
                scopeTeamIds: scopeTeamIds
            )
        case .prompt, .agent:
            // NEW-2: the picked saved PROMPT: its body plus `text` = the first
            // message, in the free request's repository. (An agent never gets
            // here: `submit` sends it into the DM.)
            return .newChat(
                teamId: teamId,
                deviceId: deviceId,
                options: options,
                text: text,
                attachmentIds: attachments,
                promptId: promptId,
                repositoryId: chatRepo,
                scopeTeamIds: scopeTeamIds
            )
        }
    }

    /// FEED-79 (EXP-1259 D10): a failed upload or send is a toast with
    /// Retry (the uploads are idempotent); the draft stays.
    private func failed(verb: String, thing: String, _ error: Error) {
        let toast = ToastItem(
            kind: .error,
            title: FeedbackStates.Errors.title(verb: verb, thing: thing),
            description: error.userFacingMessage,
            action: ToastAction(label: FeedbackStates.Starting.timeoutAction) { [weak self] in
                Task { @MainActor in self?.submit() }
            }
        )
        errorToastId = toast.id
        Toaster.shared.show(toast)
    }

    func dismissErrorToast() {
        uploadToast.dismiss()
        guard let id = errorToastId else { return }
        errorToastId = nil
        Toaster.shared.dismiss(id)
    }

    /// The strip as it landed in one team.
    struct Uploaded {
        /// The picks' own ids, in strip order.
        let picks: [String]
        let imageIds: [String]
        let files: [SteerImageMessage.File]

        var attachmentIds: [String] { imageIds + files.map(\.id) }
    }

    /// #EXP-3045: every pending file into `teamId` (the send's, or the new
    /// issue's). Each one is tried, what landed there before is not sent
    /// twice, and one that fails stays in the strip: nil, and the toast names
    /// it and offers `retry`.
    func uploadPending(teamId: String, retry: @escaping @MainActor @Sendable () -> Void) async -> Uploaded? {
        uploadToast.dismiss()
        let images = pendingImages
        let files = pendingFiles
        var removed = false
        var failures: [UploadFailure] = []
        let picks = images.map(\.id) + files.map(\.id)
        for id in picks {
            guard stripIds.contains(id) else {
                if uploads.uploaded(id.uuidString, in: teamId) == nil { removed = true }
                continue
            }
            let failed = await upload(id, teamId: teamId)
            guard !failed.isEmpty else { continue }
            if stripIds.contains(id) { failures += failed } else { removed = true }
        }
        guard failures.isEmpty else {
            uploadToast.show(failures, retry: retry)
            return nil
        }
        guard !removed else {
            // The failed one was taken out meanwhile: the strip as it is now.
            Task { @MainActor in retry() }
            return nil
        }
        return Uploaded(
            picks: picks.map(\.uuidString),
            imageIds: images.compactMap { uploads.uploaded($0.id.uuidString, in: teamId)?.id },
            files: files.compactMap { uploads.uploaded($0.id.uuidString, in: teamId) }
        )
    }

    /// EXP-1537 (`composer-send.json`): the send is out — the CURRENT field
    /// keeps what `ComposerSend` leaves (text typed meanwhile, picks added
    /// meanwhile); the subject clears.
    private func settleDraft(sent: ComposerSend.Content) {
        let after = ComposerSend.afterSend(
            outcome: .sent,
            sent: sent,
            current: ComposerSend.Content(
                text: draftText,
                attachments: pendingImages.map(\.id.uuidString) + pendingFiles.map(\.id.uuidString)
            )
        )
        if after.text != draftText { draftText = after.text }
        let kept = Set(after.attachments)
        pendingImages.removeAll { !kept.contains($0.id.uuidString) }
        pendingFiles.removeAll { !kept.contains($0.id.uuidString) }
        subjectState.clearSubject()
        // S-3: the agent row's pick is no draft: it stays.
        seededDraft = ""
    }
}

// #EXP-1841: THE composer strip (`ComposerAttachmentHost`), the same staging,
// caps, toasts and `[Image #N]` placeholders as every chat's composer.
extension AgentComposerModel: ComposerAttachmentHost {
    func attachmentsStaged() {
        touched = true
    }
}
