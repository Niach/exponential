package com.exponential.app.ui.gettingstarted

// EXP-1270 (EXP-1259 D6): Getting started ×4 = ONE block of rows (a vertical path) in
// one linear order. The pure model, a port of web
// `components/getting-started/getting-started-model.ts`
// (`deriveGettingStarted`), locked to
// `packages/domain-contract/fixtures/getting-started.json` by
// GettingStartedModelTest (which replays its `cases`, whole objects). Free of
// Room, Hilt and Compose.

/** The steps, in the fixture's `steps` order (#EXP-2175: GitHub last, optional). */
enum class GettingStartedStepKey(val wire: String) {
    Board("board"),
    Issue("issue"),
    Repository("repository"),
    Device("device"),
    Push("push"),
    Run("run"),
    Ci("ci"),
    Invite("invite"),
    Server("server"),
    Mcp("mcp"),
    Widget("widget"),
    Github("github"),
}

/** What a row's tap opens (fixture `target`). */
enum class GettingStartedTarget(val wire: String) {
    CreateBoard("create-board"),

    /** THE New composer on its Issue tab (#EXP-2973). */
    NewIssue("new-issue"),
    NewRepository("new-repository"),
    Push("push"),
    Ci("ci"),
    Github("github"),
    AddDevice("add-device"),
    Agent("agent"),
    Invite("invite"),
    AddServer("add-server"),
    Mcp("mcp"),
    Widget("widget"),
}

enum class GettingStartedPlatform(val wire: String) { Pointer("pointer"), Phone("phone") }

/** Everything the derivation reads. */
data class GettingStartedSignals(
    /** Any live (non-trashed) board in the team. */
    val hasBoard: Boolean = false,
    /** #EXP-2973: the team has an issue. */
    val hasIssue: Boolean = false,
    /** #EXP-2175: the team has a repository, hosted or linked (repositories shape). */
    val hasRepository: Boolean = false,
    /** #EXP-2175: a repository holds code (`repositories.hasCode`). */
    val hasPushedCode: Boolean = false,
    /** #EXP-2175: a synced device has its CI runner on. */
    val hasRunner: Boolean = false,
    /** #EXP-2175: a team CI run succeeded (ci_runs shape). */
    val hasGreenRun: Boolean = false,
    /** integrations.github.status → installed. */
    val githubInstalled: Boolean = false,
    /** An own `devices` row of kind `desktop`. */
    val hasDesktopDevice: Boolean = false,
    /** An own `devices` row of kind `server`. */
    val hasServerDevice: Boolean = false,
    /** A root chat in the team, running or ended (an agent's own conversation and an app's editor are none). */
    val hasCodingSession: Boolean = false,
    /** More than one member, or any open invite. */
    val hasInvitedTeam: Boolean = false,
    /** A connected team MCP server (web + IDE only). */
    val mcpConnected: Boolean = false,
    /** A widget configured (web + IDE only). */
    val hasWidget: Boolean = false,
)

/** The owner-only surfaces' gates (fixture `visibleWhen`). */
data class GettingStartedPermissions(
    val canManageMembers: Boolean = false,
    val canManageWidgets: Boolean = false,
)

/** One step of the fixture's `steps`. */
data class GettingStartedStep(
    val key: GettingStartedStepKey,
    val title: String,
    /** A concept id (packages/icons/icons.json). */
    val icon: String,
    val target: GettingStartedTarget,
    val needsDevice: Boolean = false,
    val needsRepository: Boolean = false,
    val needsRunner: Boolean = false,
    /** #EXP-2973: opens Create a board for an owner, hidden for others. */
    val needsBoard: Boolean = false,
    /** #EXP-2973: a step of the path (the only counted ones). */
    val core: Boolean = false,
    /** Never counted in `complete` (#EXP-2175: GitHub). */
    val optional: Boolean = false,
    /** False = never on iOS/Android. */
    val phones: Boolean = true,
    /** Null = everyone; else the permission it needs. */
    val visibleWhen: String? = null,
)

data class GettingStartedEntry(
    val key: GettingStartedStepKey,
    val done: Boolean,
    val target: GettingStartedTarget,
    /** The first open core step — the expanded row. */
    val next: Boolean,
    val group: GettingStartedGroup,
)

/** #EXP-2973: where a row sits: the path's open steps, the other open ones, or folded as done. */
enum class GettingStartedGroup(val wire: String) { Path("path"), Optional("optional"), Done("done") }

/** #EXP-2973: the real work that finished the path (fixture `workRows`). */
enum class GettingStartedWork(val wire: String, val label: String, val cta: String) {
    Session("session", "First session started", "Open chat"),
    Issue("issue", "First issue created", "Open issue"),
}

data class GettingStartedModel(
    /** In display order: path, optional, done. */
    val entries: List<GettingStartedEntry>,
    /** What the block leads with once the path is finished. */
    val work: GettingStartedWork?,
    val done: Int,
    val total: Int,
    val progress: String,
    val complete: Boolean,
)

object GettingStarted {
    val STEPS: List<GettingStartedStep> = listOf(
        GettingStartedStep(
            GettingStartedStepKey.Board, "Create a board", "ui-folder", GettingStartedTarget.CreateBoard,
            core = true, visibleWhen = "canManageMembers",
        ),
        GettingStartedStep(
            GettingStartedStepKey.Issue, "Create your first issue", "ui-add", GettingStartedTarget.NewIssue,
            needsBoard = true, core = true,
        ),
        GettingStartedStep(GettingStartedStepKey.Repository, "Create a repository", "ui-repository", GettingStartedTarget.NewRepository),
        GettingStartedStep(GettingStartedStepKey.Device, "Add a device", "ui-device", GettingStartedTarget.AddDevice),
        GettingStartedStep(
            GettingStartedStepKey.Push, "Push your code", "sc-push", GettingStartedTarget.Push,
            needsDevice = true, needsRepository = true,
        ),
        GettingStartedStep(
            GettingStartedStepKey.Run, "Start a session", "action-run", GettingStartedTarget.Agent,
            needsDevice = true,
        ),
        GettingStartedStep(
            GettingStartedStepKey.Ci, "See CI pass", "nav-ci", GettingStartedTarget.Ci,
            needsRunner = true,
        ),
        GettingStartedStep(
            GettingStartedStepKey.Invite, "Invite your team", "ui-invite", GettingStartedTarget.Invite,
            visibleWhen = "canManageMembers",
        ),
        GettingStartedStep(GettingStartedStepKey.Server, "Set up a server", "ui-server", GettingStartedTarget.AddServer),
        GettingStartedStep(
            GettingStartedStepKey.Mcp, "Connect your tools", "ui-mcp", GettingStartedTarget.Mcp,
            phones = false,
        ),
        GettingStartedStep(
            GettingStartedStepKey.Widget, "Feedback widget", "ui-widget", GettingStartedTarget.Widget,
            phones = false, visibleWhen = "canManageWidgets",
        ),
        GettingStartedStep(
            GettingStartedStepKey.Github, "Connect GitHub", "ui-github", GettingStartedTarget.Github,
            optional = true,
        ),
    )

    fun step(key: GettingStartedStepKey): GettingStartedStep = STEPS.first { it.key == key }

    private fun done(key: GettingStartedStepKey, s: GettingStartedSignals): Boolean = when (key) {
        GettingStartedStepKey.Board -> s.hasBoard
        GettingStartedStepKey.Issue -> s.hasIssue || s.hasCodingSession
        GettingStartedStepKey.Repository -> s.hasRepository
        GettingStartedStepKey.Github -> s.githubInstalled
        GettingStartedStepKey.Device -> s.hasDesktopDevice || s.hasServerDevice
        GettingStartedStepKey.Push -> s.hasPushedCode
        GettingStartedStepKey.Run -> s.hasCodingSession
        GettingStartedStepKey.Ci -> s.hasGreenRun
        GettingStartedStepKey.Invite -> s.hasInvitedTeam
        GettingStartedStepKey.Server -> s.hasServerDevice
        GettingStartedStepKey.Mcp -> s.mcpConnected
        GettingStartedStepKey.Widget -> s.hasWidget
    }

    private fun visible(step: GettingStartedStep, p: GettingStartedPermissions, platform: GettingStartedPlatform): Boolean {
        if (platform == GettingStartedPlatform.Phone && !step.phones) return false
        return when (step.visibleWhen) {
            null -> true
            "canManageMembers" -> p.canManageMembers
            "canManageWidgets" -> p.canManageWidgets
            else -> false
        }
    }

    /** A step's tap: the device step first, then New repository, then the
     *  device step again for its runner switch. */
    private fun targetOf(step: GettingStartedStep, s: GettingStartedSignals, hasDevice: Boolean): GettingStartedTarget = when {
        step.needsBoard && !s.hasBoard -> GettingStartedTarget.CreateBoard
        step.needsDevice && !hasDevice -> GettingStartedTarget.AddDevice
        step.needsRepository && !s.hasRepository -> GettingStartedTarget.NewRepository
        step.needsRunner && !s.hasRunner -> GettingStartedTarget.AddDevice
        else -> step.target
    }

    /**
     * The block for [signals] (#EXP-2973): the visible steps grouped into the
     * open path (`core`, the first one `next`), the open optional ones and
     * the done ones, each with its target ([targetOf]). Only core steps
     * count; a first issue or session finishes the path.
     */
    fun derive(
        signals: GettingStartedSignals,
        permissions: GettingStartedPermissions,
        platform: GettingStartedPlatform,
    ): GettingStartedModel {
        val hasDevice = signals.hasDesktopDevice || signals.hasServerDevice
        val canCreateBoard = visible(step(GettingStartedStepKey.Board), permissions, platform)
        val visible = STEPS.filter {
            visible(it, permissions, platform) && (!it.needsBoard || signals.hasBoard || canCreateBoard)
        }
        val work = when {
            signals.hasCodingSession -> GettingStartedWork.Session
            signals.hasIssue -> GettingStartedWork.Issue
            else -> null
        }
        val path = mutableListOf<GettingStartedEntry>()
        val optional = mutableListOf<GettingStartedEntry>()
        val completed = mutableListOf<GettingStartedEntry>()
        for (step in visible) {
            val done = done(step.key, signals)
            // A session finished the path: there is no first issue to show.
            if (step.key == GettingStartedStepKey.Issue && done && !signals.hasIssue) continue
            val (list, group) = when {
                done -> completed to GettingStartedGroup.Done
                step.core && work == null -> path to GettingStartedGroup.Path
                else -> optional to GettingStartedGroup.Optional
            }
            list += GettingStartedEntry(
                key = step.key,
                done = done,
                target = targetOf(step, signals, hasDevice),
                next = group == GettingStartedGroup.Path && list.isEmpty(),
                group = group,
            )
        }
        val core = visible.filter { it.core }
        val doneCount = if (work == null) core.count { done(it.key, signals) } else core.size
        val required = visible.filter { !it.optional }
        return GettingStartedModel(
            entries = path + optional + completed,
            work = work,
            done = doneCount,
            total = core.size,
            progress = if (core.isEmpty()) "" else GettingStartedCopy.progress(doneCount, core.size),
            complete = required.isNotEmpty() && required.all { done(it.key, signals) },
        )
    }
}

/** #EXP-2175 (`push`): the Push your code sheet's commands, {team} = the
 *  team's slug, {repository} = [fullName] after its last `/`. */
fun pushCommands(team: String, fullName: String, branch: String): String {
    val name = fullName.substringAfterLast('/')
    return GettingStartedCopy.PUSH_COMMANDS.joinToString("\n") { line ->
        line.replace("{team}", team).replace("{repository}", name).replace("{branch}", branch)
    }
}

/**
 * What the block renders. [loading] = the signals have not all resolved yet;
 * the block stays hidden rather than flipping a wrong count a moment later.
 */
data class GettingStartedState(
    val model: GettingStartedModel? = null,
    val loading: Boolean = true,
) {
    val complete: Boolean get() = !loading && model?.complete == true

    /** The block (and the entry) shows once loaded and until complete. */
    val visible: Boolean get() = !loading && model != null && !model.complete && model.entries.isNotEmpty()
}
