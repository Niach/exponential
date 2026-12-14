package com.exponential.app.data.db

import com.exponential.app.domain.Renames
import kotlinx.coroutines.flow.first

/**
 * #EXP-2767 (renames.json ALIASES): a link's board slug or issue identifier
 * read through the team's renames. A board's previous slug opens the board
 * (`boardForSlug`; one holding it now wins); an identifier under a previous
 * prefix finds the issue under its current identifier (`currentIdentifier`).
 */
suspend fun ExponentialDatabase.boardIdForSlug(teamId: String, slug: String): String? {
    val boards = boardDao().observeByTeam(teamId).first()
    return Renames.boardForSlug(slug, boards.map { Renames.SlugHolder(it.id, it.slug, it.previousSlugs) })
}

/** The synced issue of team [teamId] an identifier names, as written or under its current prefix. */
suspend fun ExponentialDatabase.issueIdForTeamRef(teamId: String, identifier: String): String? {
    issueDao().findIdByTeamRef(teamId, identifier)?.let { return it }
    val boards = boardDao().observeByTeam(teamId).first()
    val current = Renames.currentIdentifier(identifier, boards.map { Renames.PrefixHolder(it.prefix, it.previousPrefixes) })
    return if (current != identifier.uppercase()) issueDao().findIdByTeamRef(teamId, current) else null
}
