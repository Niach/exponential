package com.exponential.app.domain

/**
 * #EXP-2305 (packages/domain-contract/fixtures/device-sharing.json, THE spec;
 * TS reference `device-sharing.ts`): a device's teams ×4: Sessions, CI and
 * Members' Assistants, each a compact team picker (scope-picker.json
 * `devicePick`, [ScopePicker.deviceToggle]). Replayed by `DeviceSharingTest`
 * (`sectionCases`, `rowCases`, `confirmCases`, `pickupCases`,
 * `dispatchCases`, `orderCases` and the copy).
 */
object DeviceSharing {

    /** The fixture's `copy`, byte-identical ×4. */
    object Copy {
        const val SECTION = "Teams"
        const val SESSIONS_LABEL = "Sessions"
        const val SESSIONS_DESCRIPTION = "Teammates in these teams can start sessions here, in the sandbox."
        const val CI_LABEL = "CI"
        const val CI_DESCRIPTION = "Runs these teams' pipelines and hosted repository jobs here, in the sandbox."
        const val ASSISTANTS_DESCRIPTION = "Members of these teams can run their own Assistant here."
        const val NO_TEAMS = "Join a team to share this device."
    }

    object TestIds {
        const val SECTION = "device-teams"
        const val SESSIONS = "device-teams-sessions"
        const val CI = "device-teams-ci"
        const val ASSISTANTS = "device-teams-assistants"

        fun of(row: RowId): String = when (row) {
            RowId.Sessions -> SESSIONS
            RowId.Ci -> CI
            RowId.Assistants -> ASSISTANTS
        }
    }

    enum class Section(val wire: String) { Hidden("hidden"), NoTeams("noTeams"), Rows("rows") }

    enum class RowId(val wire: String) { Sessions("sessions"), Ci("ci"), Assistants("assistants") }

    /** A row's label + description (Members' Assistants = member-space's opt-in copy). */
    fun label(row: RowId): String = when (row) {
        RowId.Sessions -> Copy.SESSIONS_LABEL
        RowId.Ci -> Copy.CI_LABEL
        RowId.Assistants -> MemberSpace.Copy.OPT_IN
    }

    fun description(row: RowId): String = when (row) {
        RowId.Sessions -> Copy.SESSIONS_DESCRIPTION
        RowId.Ci -> Copy.CI_DESCRIPTION
        RowId.Assistants -> Copy.ASSISTANTS_DESCRIPTION
    }

    /** Which state the Teams section of a device's settings renders. */
    fun deviceTeamsSection(mine: Boolean, teams: Int): Section = when {
        !mine -> Section.Hidden
        teams > 0 -> Section.Rows
        else -> Section.NoTeams
    }

    /** One row: [description] replaces the row's own while disabled;
     *  [options] = `assistants`' pickable team ids (null = every team). */
    data class Row(
        val id: RowId,
        val disabled: Boolean,
        val description: String? = null,
        val options: List<String>? = null,
    )

    /** The pickers' team order: name (case-insensitive), then id. */
    fun <T> deviceTeamOrder(teams: List<T>, id: (T) -> String, name: (T) -> String): List<T> =
        teams.sortedWith(compareBy<T>({ name(it).lowercase() }, { id(it) }))

    fun deviceTeamOrder(teams: List<ScopePicker.Team>): List<ScopePicker.Team> =
        deviceTeamOrder(teams, { it.id }, { it.name })

    /** The section's rows, in order. [assistantsDisabled] = member-space
     *  `optInRow`'s detail when disabled, else null; [teamIds] = the
     *  viewer's teams (picker order), null = [sharedTeamIds] as is. */
    fun deviceTeamRows(
        kind: String?,
        platform: String?,
        sharedTeamIds: List<String>,
        assistantsDisabled: String?,
        teamIds: List<String>? = null,
    ): List<Row> {
        val rows = mutableListOf(Row(RowId.Sessions, disabled = false))
        rows += if (RunnerSettings.unsupported(kind, platform)) {
            Row(RowId.Ci, disabled = true, description = RunnerSettings.Copy.NOTICE.getValue(RunnerSettings.Notice.Unsupported).title)
        } else {
            Row(RowId.Ci, disabled = false)
        }
        val shared = sharedTeamIds.toSet()
        val options = teamIds?.filter { it in shared } ?: sharedTeamIds
        if (options.isNotEmpty()) {
            rows += if (assistantsDisabled != null) {
                Row(RowId.Assistants, disabled = true, description = assistantsDisabled, options = options)
            } else {
                Row(RowId.Assistants, disabled = false, options = options)
            }
        }
        return rows
    }

    sealed interface Confirm {
        /** device-sandbox.json `copy.share*` ({team} = the first added team). */
        data class Share(val team: String) : Confirm
        /** prompts.json `unshare-device` ({team} = the removed teams' label). */
        data class Unshare(val team: String) : Confirm
        /** member-space.json `copy.optIn*`. */
        data object OptIn : Confirm
    }

    /** What a picker change asks before its write, in order (removal first). */
    fun deviceTeamsConfirm(
        row: RowId,
        prev: List<String>,
        next: List<String>,
        sharedTeamIds: List<String>,
        sandbox: Boolean,
        teams: List<ScopePicker.Team>,
    ): List<Confirm> {
        val added = next.filter { it !in prev }
        val removed = prev.filter { it !in next }
        val asks = mutableListOf<Confirm>()
        when (row) {
            RowId.Sessions -> {
                if (removed.isNotEmpty()) asks += Confirm.Unshare(ScopePicker.deviceLabel(teams, removed))
                if (added.isNotEmpty() && sharedTeamIds.isEmpty() && !sandbox) {
                    asks += Confirm.Share(teams.firstOrNull { it.id in added }?.name.orEmpty())
                }
            }
            RowId.Assistants -> if (added.isNotEmpty()) asks += Confirm.OptIn
            RowId.Ci -> Unit
        }
        return asks
    }

    data class Pickup(val allowed: Boolean, val sandboxed: Boolean)

    /** Whether a session may start on a device, and sandboxed: the owner
     *  always (unsandboxed), a teammate only in a shared team. */
    fun devicePickup(owner: Boolean, teamId: String, sharedTeamIds: List<String>): Pickup = when {
        owner -> Pickup(allowed = true, sandboxed = false)
        teamId in sharedTeamIds -> Pickup(allowed = true, sandboxed = true)
        else -> Pickup(allowed = false, sandboxed = false)
    }

    /** Whether a device runs team [teamId]'s CI and eCode jobs. */
    fun runnerServes(runnerTeamIds: List<String>, teamId: String): Boolean = teamId in runnerTeamIds
}
