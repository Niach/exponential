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
    /** Any `coding_sessions` row in the team, running or ended. */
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
    /** Listed, never next, never counted (#EXP-2175: GitHub). */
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
    /** The first step not done — the expanded row. */
    val next: Boolean,
)

data class GettingStartedModel(
    val entries: List<GettingStartedEntry>,
    val done: Int,
    val total: Int,
    val progress: String,
    val complete: Boolean,
)

object GettingStarted {
    val STEPS: List<GettingStartedStep> = listOf(
        GettingStartedStep(GettingStartedStepKey.Board, "Create a board", "ui-folder", GettingStartedTarget.CreateBoard),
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
        step.needsDevice && !hasDevice -> GettingStartedTarget.AddDevice
        step.needsRepository && !s.hasRepository -> GettingStartedTarget.NewRepository
        step.needsRunner && !s.hasRunner -> GettingStartedTarget.AddDevice
        else -> step.target
    }

    /**
     * The block for [signals]: the visible steps in order, each done or not,
     * its target ([targetOf]), the first open non-optional one marked `next`;
     * `{done} of {total}` and complete count the non-optional steps only.
     */
    fun derive(
        signals: GettingStartedSignals,
        permissions: GettingStartedPermissions,
        platform: GettingStartedPlatform,
    ): GettingStartedModel {
        val hasDevice = signals.hasDesktopDevice || signals.hasServerDevice
        val visible = STEPS.filter { visible(it, permissions, platform) }
        val nextIndex = visible.indexOfFirst { !it.optional && !done(it.key, signals) }
        val entries = visible.mapIndexed { index, step ->
            GettingStartedEntry(
                key = step.key,
                done = done(step.key, signals),
                target = targetOf(step, signals, hasDevice),
                next = index == nextIndex,
            )
        }
        val counted = entries.filterIndexed { index, _ -> !visible[index].optional }
        val doneCount = counted.count { it.done }
        val total = counted.size
        return GettingStartedModel(
            entries = entries,
            done = doneCount,
            total = total,
            progress = GettingStartedCopy.progress(doneCount, total),
            complete = total > 0 && doneCount == total,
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
