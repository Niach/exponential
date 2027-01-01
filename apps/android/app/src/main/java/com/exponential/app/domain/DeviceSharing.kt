package com.exponential.app.domain

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

/**
 * #EXP-2305 (packages/domain-contract/fixtures/device-sharing.json, THE spec;
 * TS reference `device-sharing.ts`): a device's Teams ×4: Sessions
 * (`shared_team_ids`), CI (`runner_team_ids`) and Members' Assistants
 * (`assistant_team_ids`), each ONE multiple genUI Select. Replayed by
 * `DeviceSharingTest` (`sectionCases`, `rowCases`, `selectCases`,
 * `changeCases`, `labelCases`, `confirmCases`, `pickupCases`,
 * `dispatchCases`) and the copy byte for byte.
 */
object DeviceSharing {

    /** The fixture's `copy`. */
    object Copy {
        const val SECTION = "Teams"
        const val SESSIONS_LABEL = "Sessions"
        const val SESSIONS_DESCRIPTION = "Teammates in these teams can start sessions here, in the sandbox."
        const val CI_LABEL = "CI"
        const val CI_DESCRIPTION = "Runs these teams' pipelines and hosted repository jobs here."
        const val ASSISTANTS_DESCRIPTION = "Members of these teams can run their own Assistant here."
        const val NO_TEAMS = "Join a team to share this device."
        const val NONE = "No teams"
        const val ALL = "All teams"
    }

    /** The fixture's `testIds`. */
    object TestIds {
        const val SECTION = "device-teams"
        fun row(row: Row) = "device-teams-${row.wire}"
    }

    enum class Section { Hidden, NoTeams, Rows }

    enum class Row(val wire: String) {
        Sessions("sessions"), Ci("ci"), Assistants("assistants");

        companion object {
            fun of(wire: String): Row = entries.first { it.wire == wire }
        }
    }

    data class Team(val id: String, val name: String, val image: String? = null)

    /** Which state the section renders. */
    fun section(mine: Boolean, teams: Int): Section = when {
        !mine -> Section.Hidden
        teams > 0 -> Section.Rows
        else -> Section.NoTeams
    }

    data class RowState(
        val id: Row,
        val disabled: Boolean,
        /** Replaces the row's description while disabled. */
        val description: String? = null,
        /** `assistants`: the team ids it may pick (null = every team). */
        val options: List<String>? = null,
    )

    /** A row's label and (enabled) description. */
    fun rowCopy(row: Row): Pair<String, String> = when (row) {
        Row.Sessions -> Copy.SESSIONS_LABEL to Copy.SESSIONS_DESCRIPTION
        Row.Ci -> Copy.CI_LABEL to Copy.CI_DESCRIPTION
        Row.Assistants -> MemberSpace.Copy.OPT_IN to Copy.ASSISTANTS_DESCRIPTION
    }

    /** The section's rows, in order. [assistantsDisabled] = member-space
     *  `optInRow`'s detail when disabled, else null; [teamIds] = the
     *  viewer's team order (null = [sharedTeamIds] as is). */
    fun rows(
        kind: String?,
        platform: String?,
        sharedTeamIds: List<String>,
        runnerTeamIds: List<String> = emptyList(),
        assistantsDisabled: String?,
        teamIds: List<String>? = null,
    ): List<RowState> {
        val rows = mutableListOf(RowState(Row.Sessions, disabled = false))
        // phone-runner.json: a phone runs no CI and hosts no member spaces.
        if (kind == "phone") return rows
        rows += if (RunnerSettings.unsupported(kind, platform) && runnerTeamIds.isEmpty()) {
            RowState(Row.Ci, disabled = true, description = RunnerSettings.Copy.NOTICE.getValue(RunnerSettings.Notice.Unsupported).title)
        } else {
            RowState(Row.Ci, disabled = false)
        }
        val shared = sharedTeamIds.toSet()
        val options = teamIds?.filter { it in shared } ?: sharedTeamIds
        if (options.isNotEmpty()) {
            rows += if (assistantsDisabled != null) {
                RowState(Row.Assistants, disabled = true, description = assistantsDisabled, options = options)
            } else {
                RowState(Row.Assistants, disabled = false, options = options)
            }
        }
        return rows
    }

    /** The row's genUI Select node props (`selectCases`). [options] = the
     *  team ids it offers (null = every team). */
    fun selectProps(row: Row, teams: List<Team>, teamIds: List<String>, options: List<String>? = null, disabled: Boolean): JsonObject {
        val offered = if (options != null) teams.filter { it.id in options } else teams
        val picked = teamIds.toSet()
        val label = rowCopy(row).first
        return buildJsonObject {
            put("triggerVariant", "button")
            put("name", row.wire)
            put("label", label)
            put("title", label)
            put("placeholder", Copy.NONE)
            put("multiple", true)
            put("value", offered.filter { it.id in picked }.joinToString(",") { it.id })
            put("countLabel", names(offered.filter { it.id in picked }.map { it.name }))
            putJsonArray("options") {
                for (team in offered) add(buildJsonObject {
                    put("label", team.name)
                    put("value", team.id)
                    put("image", team.image ?: "")
                })
            }
            if (offered.size > 1) putJsonArray("presets") { add(buildJsonObject { put("label", Copy.ALL) }) }
            if (disabled) put("disabled", true)
        }
    }

    /** The Select's `change {value}` as the row's new set, in option order. */
    fun change(teams: List<Team>, value: List<String>): List<String> {
        val picked = value.map { it.trim() }.filter { it.isNotEmpty() }.toSet()
        return teams.filter { it.id in picked }.map { it.id }
    }

    /** The comma-list form (`GenUiSelect`'s multiple value). */
    fun change(teams: List<Team>, value: String): List<String> = change(teams, value.split(','))

    /** What the trigger reads for a set: No teams, a name, All teams, the names. */
    fun label(teams: List<Team>, teamIds: List<String>): String {
        val picked = change(teams, teamIds)
        return when {
            picked.isEmpty() -> Copy.NONE
            picked.size == 1 -> teams.first { it.id == picked[0] }.name
            picked.size == teams.size -> Copy.ALL
            else -> names(teams.filter { it.id in picked }.map { it.name })
        }
    }

    /** The longest text of several names (`namesMax`). */
    const val NAMES_MAX = 18

    /**
     * Several picked teams by name (`namesCases`): every name while they fit
     * [NAMES_MAX], else the first and the number of the others.
     */
    fun names(names: List<String>): String {
        if (names.size < 2) return names.firstOrNull() ?: ""
        val all = names.joinToString(", ")
        if (all.codePointCount(0, all.length) <= NAMES_MAX) return all
        val rest = " +${names.size - 1}"
        return SettingsDialog.clipText(names[0], NAMES_MAX - rest.length) + rest
    }

    sealed interface Confirm {
        data class Share(val team: String) : Confirm
        data class Unshare(val team: String) : Confirm
        data object OptIn : Confirm
    }

    /** What a picker change asks before its write, in order (removal first). */
    fun confirms(
        row: Row,
        prev: List<String>,
        next: List<String>,
        sharedTeamIds: List<String>,
        sandbox: Boolean,
        teams: List<Team>,
    ): List<Confirm> {
        val added = next.filter { it !in prev }
        val removed = prev.filter { it !in next }
        val asks = mutableListOf<Confirm>()
        when (row) {
            Row.Sessions -> {
                if (removed.isNotEmpty()) asks += Confirm.Unshare(label(teams, removed))
                if (added.isNotEmpty() && sharedTeamIds.isEmpty() && !sandbox) {
                    asks += Confirm.Share(teams.firstOrNull { it.id in added }?.name.orEmpty())
                }
            }
            Row.Assistants -> if (added.isNotEmpty()) asks += Confirm.OptIn
            Row.Ci -> Unit
        }
        return asks
    }

    /** The writes a change makes, removals first (`sessions`/`assistants`:
     *  one per changed team, `on` = added; `ci` writes the whole set). */
    fun writes(prev: List<String>, next: List<String>): List<Pair<String, Boolean>> {
        val added = next.filter { it !in prev }
        val removed = prev.filter { it !in next }
        return removed.map { it to false } + added.map { it to true }
    }

    data class Pickup(val allowed: Boolean, val sandboxed: Boolean)

    /** Whether a session may start on a device, and sandboxed (the owner is never restricted). */
    fun pickup(owner: Boolean, teamId: String, sharedTeamIds: List<String>): Pickup = when {
        owner -> Pickup(allowed = true, sandboxed = false)
        teamId in sharedTeamIds -> Pickup(allowed = true, sandboxed = true)
        else -> Pickup(allowed = false, sandboxed = false)
    }

    /** Whether a device runs team [teamId]'s CI and eCode jobs. */
    fun runnerServes(runnerTeamIds: List<String>, teamId: String): Boolean = teamId in runnerTeamIds
}
