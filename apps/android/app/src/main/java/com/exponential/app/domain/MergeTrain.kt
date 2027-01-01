package com.exponential.app.domain

/**
 * #EXP-1710 (fixtures/merge-train.json, epic #EXP-1704): the merge train's
 * client half ×Android — the header STATUS pill, the `…` menu entries
 * and the `pr_merge` event copy. Mirrors the TS reference
 * `packages/domain-contract/src/merge-train.ts` (THE STATUS PILL,
 * THE `…` MENU); `MergeTrainTest` replays the fixture's `statusPill` and
 * `menu` cases. The server (#EXP-1709) owns every state: clients only
 * read the synced `pull_requests.merge_*` columns and `teams.merge_mode`.
 */
object MergeTrain {

    /** merge-train.json `copy`. */
    object Copy {
        object Pill {
            const val DRAFT = "Draft"
            const val CHECKS_RUNNING = "Checks running"
            const val SESSION_WORKING = "Session working"
            const val QUEUED = "Queued"
            const val QUEUED_AT = "Queued · {position}"
            const val TESTING = "Testing"
            const val TESTING_WITH = "Testing with {count}"
            const val MERGED = "Merged"
            const val CONFLICT = "Conflict"
            const val FAILING = "Checks failing"
            const val ON_HOLD = "On hold"
            const val STUCK = "Auto-merge stuck"
            const val NEEDS_APPROVAL = "Needs approval"
            const val FORGE_ERROR = "GitHub error, retrying"
        }

        object Menu {
            const val MERGE_NOW = "Merge now"
            const val HOLD = "Hold auto-merge"
            const val RESUME = "Resume auto-merge"
            const val RUN_FIRST = "Run checks first"
            const val STOP_FIRST = "Stop running first"
        }

        object Settings {
            const val LABEL = "Merge"
            const val AUTO = "Automatic"
            const val APPROVAL = "After approval"
        }

        /** `pr_merge` event lines by `mergeOutcome`. */
        val EVENTS: Map<String, String> = mapOf(
            "merged" to "Merged PR {pr}",
            "conflict" to "Conflict on PR {pr}",
            "failing" to "Checks failing on PR {pr}",
            "held" to "Auto-merge stopped on PR {pr}",
        )
    }

    /** merge-train.json `testIds`. */
    object TestIds {
        const val STATUS_PILL = "pr-merge-status"
        const val MERGE_NOW = "pr-merge-now"
        const val HOLD = "pr-merge-hold"
        const val RESUME = "pr-merge-resume"
        const val RUN_FIRST = "pr-run-first"
        const val SETTINGS_ROW = "settings-merge-mode"
    }

    /** contract teamMergeMode. */
    const val MODE_AUTO = "auto"
    const val MODE_APPROVAL = "approval"

    /** The `pr_merge` event template for [outcome]; null = an unknown or
     *  missing outcome (the caller keeps its fallback copy). */
    fun eventTemplate(outcome: String?): String? = outcome?.let { Copy.EVENTS[it] }

    // ── THE STATUS PILL ────────────────────────────────────────────────────

    data class StatusPillInput(
        /** contract prMergeState. */
        val state: String,
        /** What a `checks` PR still waits for (`draft` | `failing` | `checks` | `session` | `approval`). */
        val wait: String?,
        val position: Int? = null,
        /** PRs in the testing batch, this one included. */
        val batchSize: Int? = null,
        /** `person` | `bounces` | `timeout`. */
        val holdReason: String? = null,
        val stack: Boolean,
        /** The PR's check rows (a status pill with none is readonly). */
        val checks: Int,
        /** #EXP-2512: a runner declined its waiting job (pr-checks.json `prHeld`). */
        val held: PrChecks.Held? = null,
    )

    /** [glyph] = an icons.json concept (`spinner` = THE Spinner); [tone]
     *  `red` tints only the glyph; [tap] `approve` = the merge confirm then
     *  the queue, `checks` = the Checks submenu, null = readonly; [confirm]
     *  `merge` | `stack` on `approve`. */
    data class StatusPillView(
        val label: String,
        val glyph: String,
        val tone: String,
        val primary: Boolean,
        val tap: String?,
        val confirm: String? = null,
    )

    /** merge-train.json `statusPill` inputs, case for case in fixture order
     *  (the styleguide `pr-checks` specimen draws every one; MergeTrainTest
     *  proves the list equal to the fixture's). */
    val SPECIMEN: List<StatusPillInput> = listOf(
        StatusPillInput(state = "draft", wait = "draft", position = null, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "checks", wait = "checks", position = null, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "checks", wait = "session", position = null, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "queued", wait = null, position = 2, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "queued", wait = null, position = 1, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "queued", wait = null, position = 11, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "queued", wait = null, position = 23, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "testing", wait = null, position = null, batchSize = 4, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "testing", wait = null, position = null, batchSize = 1, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "merged", wait = null, position = null, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "conflict", wait = null, position = null, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "failing", wait = "failing", position = null, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "held", wait = null, position = null, batchSize = null, holdReason = "person", stack = false, checks = 3),
        StatusPillInput(state = "held", wait = null, position = null, batchSize = null, holdReason = "bounces", stack = false, checks = 3),
        StatusPillInput(state = "queued", wait = null, position = 3, batchSize = null, holdReason = null, stack = false, checks = 0),
        StatusPillInput(state = "checks", wait = "approval", position = null, batchSize = null, holdReason = null, stack = false, checks = 0),
        StatusPillInput(state = "checks", wait = "approval", position = null, batchSize = null, holdReason = null, stack = true, checks = 3),
        StatusPillInput(state = "queued", wait = "forge", position = 1, batchSize = null, holdReason = null, stack = false, checks = 3),
        // #EXP-2942: no CI runner online.
        StatusPillInput(state = "queued", wait = "runner", position = 1, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "testing", wait = null, batchSize = 2, stack = false, checks = 3, held = PrChecks.Held(null, "offline")),
        StatusPillInput(state = "queued", wait = "owner", position = 1, batchSize = null, holdReason = null, stack = false, checks = 3),
        StatusPillInput(state = "testing", wait = null, batchSize = 2, stack = false, checks = 3, held = PrChecks.Held(null, "owner")),
        // #EXP-2512: a runner's hold.
        StatusPillInput(state = "checks", wait = "checks", stack = false, checks = 10, held = PrChecks.Held("mint", "game")),
        StatusPillInput(state = "testing", wait = null, batchSize = 3, stack = false, checks = 10, held = PrChecks.Held("mint", "fullscreen")),
        StatusPillInput(state = "checks", wait = "session", stack = false, checks = 10, held = PrChecks.Held("mint", "game")),
    )

    /** 1st 2nd 3rd 4th 11th 12th 13th 21st. */
    fun ordinal(n: Int): String {
        val rem100 = n % 100
        if (rem100 in 11..13) return "${n}th"
        val suffix = when (n % 10) {
            1 -> "st"
            2 -> "nd"
            3 -> "rd"
            else -> "th"
        }
        return "$n$suffix"
    }

    fun statusPill(input: StatusPillInput): StatusPillView {
        val copy = Copy.Pill
        fun status(label: String, glyph: String, tone: String = "muted") = StatusPillView(
            label = label,
            glyph = glyph,
            tone = tone,
            primary = false,
            tap = if (input.checks > 0) "checks" else null,
        )
        return when (input.state) {
            "draft" -> status(copy.DRAFT, "pr-draft")
            // #FEED-314: the forge refused its landing; the worker retries.
            "queued" -> when (input.wait) {
                "forge" -> status(copy.FORGE_ERROR, "ci-queued", "red")
                // #EXP-2942: it needs a CI runner and none is online.
                "runner" -> status(PrChecks.HeldCopy.OFFLINE, "ci-queued")
                "owner" -> status(PrChecks.HeldCopy.OWNER, "ci-queued")
                else -> status(
                    input.position?.takeIf { it > 0 }?.let { copy.QUEUED_AT.replace("{position}", ordinal(it)) } ?: copy.QUEUED,
                    "ci-queued",
                )
            }
            "testing" -> input.held?.let { status(PrChecks.heldText(it), "ci-queued") } ?: run {
                val others = (input.batchSize ?: 1) - 1
                status(if (others > 0) copy.TESTING_WITH.replace("{count}", others.toString()) else copy.TESTING, "spinner")
            }
            "merged" -> status(copy.MERGED, "pr-merged")
            "conflict" -> status(copy.CONFLICT, "pr-conflict", "red")
            "failing" -> status(copy.FAILING, "ci-failed", "red")
            "held" -> if (input.holdReason == "person") status(copy.ON_HOLD, "pr-hold") else status(copy.STUCK, "pr-hold", "red")
            // `checks` (and an unknown state from a newer server).
            else -> when (input.wait) {
                "approval" -> StatusPillView(
                    label = copy.NEEDS_APPROVAL,
                    glyph = "pr-merged",
                    tone = "muted",
                    primary = true,
                    tap = "approve",
                    confirm = if (input.stack) "stack" else "merge",
                )
                "session" -> status(copy.SESSION_WORKING, "spinner")
                else -> input.held?.let { status(PrChecks.heldText(it), "ci-queued") } ?: status(copy.CHECKS_RUNNING, "spinner")
            }
        }
    }

    /** Web `prMergeState`: the PR's own state wins (merged → `merged`,
     *  draft → `draft`), else its synced `merge_state`. */
    fun prMergeState(state: String, mergeState: String): String = when (state) {
        "merged" -> "merged"
        "draft" -> "draft"
        else -> mergeState
    }

    /** A viewer (not a member) cannot approve: `Needs approval` reads as a
     *  plain status (same label and glyph, not primary, tap = the Checks
     *  submenu when the PR has rows, else readonly). */
    fun forViewer(view: StatusPillView, member: Boolean, checks: Int): StatusPillView =
        if (member || view.tap != "approve") view
        else view.copy(primary = false, tap = if (checks > 0) "checks" else null, confirm = null)

    // ── THE `…` MENU ───────────────────────────────────────────────────────

    enum class MenuEntry(val wire: String) {
        Checks("checks"),
        RunFirst("run-first"),
        StopFirst("stop-first"),
        MergeNow("merge-now"),
        Hold("hold"),
        Resume("resume"),
        ClosePr("close-pr"),
    }

    /**
     * The header `…` (the chat menu): checks
     * (any viewer, any PR with rows), Run checks first | Stop running first
     * (#EXP-2994, owners: [first] = it goes first, [waiting] = a run of our own
     * CI is still pending), Merge now (owners; a live PR not draft,
     * merged or conflict), Hold | Resume auto-merge (members; a live PR not
     * draft or merged: Resume while held), Close PR (members, live PR).
     * [state] = contract prState of the guide PR (null = none).
     */
    fun mergeMenuEntries(
        state: String?,
        member: Boolean,
        owner: Boolean,
        checks: Int,
        mergeState: String?,
        first: Boolean = false,
        waiting: Boolean = false,
    ): List<MenuEntry> {
        if (state == null) return emptyList()
        val entries = mutableListOf<MenuEntry>()
        if (checks > 0) entries += MenuEntry.Checks
        val live = state == "open" || state == "draft"
        if (!live || !member) return entries
        val ms = mergeState ?: "checks"
        if (owner && (first || waiting)) entries += if (first) MenuEntry.StopFirst else MenuEntry.RunFirst
        if (owner && ms != "draft" && ms != "merged" && ms != "conflict") entries += MenuEntry.MergeNow
        if (ms != "draft" && ms != "merged") entries += if (ms == "held") MenuEntry.Resume else MenuEntry.Hold
        entries += MenuEntry.ClosePr
        return entries
    }

    /** `Testing with N`'s batch: the synced PRs sharing [trainId] (null = none). */
    fun batchSize(trainId: String?, trainIds: List<String?>): Int? =
        trainId?.let { id -> trainIds.count { it == id } }

    /** What this app showed of a PR (`approvalChanges`): the commit of its
     *  changes, and whether its last approval was refused as out of date. */
    data class ApprovalChanges(val changes: String? = null, val refused: Boolean = false)

    sealed interface ApprovalEvent {
        data class Loaded(val headSha: String?, val files: Int) : ApprovalEvent
        data class Shown(val headSha: String?) : ApprovalEvent
        data object Refused : ApprovalEvent
    }

    /** The first load counts; later only changes on screen do, and after a
     *  refusal nothing else. */
    fun approvalChanges(state: ApprovalChanges, event: ApprovalEvent): ApprovalChanges {
        val (headSha, counts) = when (event) {
            ApprovalEvent.Refused -> return ApprovalChanges(changes = null, refused = true)
            is ApprovalEvent.Shown -> event.headSha to true
            is ApprovalEvent.Loaded ->
                event.headSha to (event.files == 0 || (state.changes == null && !state.refused))
        }
        if (headSha.isNullOrEmpty() || !counts) return state
        return ApprovalChanges(changes = headSha, refused = false)
    }

    /** One PR that lands: its [seen] state and the commits its check rows are about. */
    data class ApprovalPr(val id: String, val seen: ApprovalChanges, val checks: List<String>)

    data class ApprovalSeen(val headSha: String?, val look: Boolean)

    /** The commit an approval names for one PR (`approvalSeen`): the one its
     *  changes showed, else the one commit the [checks] rows are about.
     *  `look` = the person opens the changes first. */
    fun approvalSeen(seen: ApprovalChanges, checks: List<String>): ApprovalSeen = when {
        seen.changes != null -> ApprovalSeen(seen.changes, look = false)
        seen.refused -> ApprovalSeen(null, look = true)
        else -> ApprovalSeen(checks.distinct().singleOrNull(), look = false)
    }

    /** [look] = the PR to look at first, else the commits the call names. */
    data class ApprovalCall(
        val look: String? = null,
        val headSha: String? = null,
        val heads: Map<String, String>? = null,
    )

    /** The approve call over the PRs that land, bottom first (`approvalCall`). */
    fun approvalCall(prs: List<ApprovalPr>, stack: Boolean): ApprovalCall {
        val seen = prs.map { it.id to approvalSeen(it.seen, it.checks) }
        seen.firstOrNull { it.second.look }?.let { return ApprovalCall(look = it.first) }
        if (!stack) return ApprovalCall(headSha = seen.firstOrNull()?.second?.headSha)
        val named = seen.mapNotNull { (id, pr) -> pr.headSha?.let { id to it } }.toMap()
        return ApprovalCall(heads = named.takeIf { it.isNotEmpty() })
    }

    /** A PR that lands with an approval. */
    data class LandingPr(val id: String, val number: Int?)

    /** The PRs a refused approval is about (`approvalRefused`): the one the
     *  server's [message] names, else all of them. */
    fun approvalRefused(message: String, prs: List<LandingPr>): List<String> {
        val named = prs.filter { it.number != null && message.startsWith("#${it.number} ") }
        return named.ifEmpty { prs }.map { it.id }
    }
}
