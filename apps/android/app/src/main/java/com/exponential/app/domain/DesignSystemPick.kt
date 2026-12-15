package com.exponential.app.domain

/**
 * #EXP-2772 (design-systems.json `composerPick`, composer-menu.json
 * `design-system`): THE + menu's Design pick of a NEW session ×4, the mirror
 * of TS `composerPick` in packages/domain-contract/src/design-systems.ts,
 * replayed off `pickCases` (`DesignSystemPickTest`).
 */
object DesignSystemPick {
    const val NONE = "none"
    const val TITLE = "Design system"
    const val NONE_LABEL = "None"

    data class System(val id: String, val name: String, val publishedVersion: Int)

    /** A repository's override (`design_system_defaults` with a repository). */
    sealed interface RepositoryOverride {
        data object Inherit : RepositoryOverride
        data object None : RepositoryOverride
        data class Pinned(val designSystemId: String, val version: Int) : RepositoryOverride
    }

    data class Option(val value: String, val label: String)

    data class Pick(
        val visible: Boolean,
        val options: List<Option>,
        val default: String,
        val value: String,
        val label: String,
        /** The start's `designSystemPick`; null = left out. */
        val send: String?,
    )

    /** `pickup` precedence: the repository's override, then the team
     *  default, else none (TS `resolveDesignSystem`); the system id or null. */
    fun resolve(repository: RepositoryOverride?, teamDefault: String?, systems: Map<String, Int>): String? {
        when (repository) {
            RepositoryOverride.None -> return null
            is RepositoryOverride.Pinned -> {
                val published = systems[repository.designSystemId] ?: return null
                if (repository.version < 1 || repository.version > published) return null
                return repository.designSystemId
            }
            else -> Unit
        }
        if (teamDefault.isNullOrEmpty()) return null
        val published = systems[teamDefault] ?: return null
        return teamDefault.takeIf { published >= 1 }
    }

    fun composerPick(
        systems: List<System>,
        teamDefault: String?,
        repository: RepositoryOverride?,
        /** The person's pick (a system id or [NONE]); null = untouched. */
        picked: String?,
    ): Pick {
        val published = systems
            .filter { it.publishedVersion >= 1 }
            .sortedWith(compareBy<System> { it.name.lowercase() }.thenBy { it.id })
        val options = published.map { Option(it.id, it.name) } + Option(NONE, NONE_LABEL)
        val fallback = resolve(repository, teamDefault, systems.associate { it.id to it.publishedVersion }) ?: NONE
        val default = if (options.any { it.value == fallback }) fallback else NONE
        val value = if (picked != null && options.any { it.value == picked }) picked else default
        return Pick(
            visible = published.isNotEmpty(),
            options = options,
            default = default,
            value = value,
            label = options.first { it.value == value }.label,
            send = value.takeIf { it != default },
        )
    }
}
