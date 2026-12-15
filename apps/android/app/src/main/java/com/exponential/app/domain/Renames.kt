package com.exponential.app.domain

import java.text.Normalizer

/**
 * #EXP-2767 + FEED-390 (fixtures/renames.json): renaming a team's slug and a
 * board's slug and prefix; the old ones stay aliases. The pure rules ×4
 * (TS reference packages/domain-contract/src/renames.ts; RenamesTest replays
 * every case list).
 */
object Renames {
    const val SLUG_MAX = 48
    val RESERVED_SLUGS = listOf("default")

    /** renames.json `copy`. */
    object Copy {
        const val SLUG_LABEL = "URL"
        const val PREFIX_LABEL = "Prefix"
        const val SLUG_INVALID = "Use lowercase letters, digits and single dashes"
        const val SLUG_TAKEN = "This URL is taken"
        const val PREFIX_INVALID = "1–4 letters or digits, starting with a letter"
        const val PREFIX_TAKEN = "This prefix is taken"
    }

    private val MARKS = Regex("[̀-ͯ]")
    private val NON_SLUG = Regex("[^a-z0-9]+")
    private val EDGE_DASHES = Regex("^-+|-+$")
    private val TRAILING_DASHES = Regex("-+$")

    /** The slug a name suggests (`suggestCases`); `""` when it has none. */
    fun slugSuggestion(name: String): String {
        val folded = Normalizer.normalize(name.lowercase(), Normalizer.Form.NFKD).replace(MARKS, "")
        return folded.replace(NON_SLUG, "-").replace(EDGE_DASHES, "").take(SLUG_MAX).replace(TRAILING_DASHES, "")
    }

    /** The URL row's draft (`draftCases`): [edited] = the person typed into the URL row. */
    fun slugDraft(savedName: String, savedSlug: String, name: String, slug: String, edited: Boolean): String = when {
        edited -> slug
        name.trim() == savedName.trim() -> savedSlug
        else -> slugSuggestion(name).ifEmpty { savedSlug }
    }

    private val SLUG_RE = Regex("^[a-z0-9]+(?:-[a-z0-9]+)*$")

    /** A slug teams and boards may take (`slugCases`). */
    fun validSlug(slug: String): Boolean = slug.length <= SLUG_MAX && SLUG_RE.matches(slug) && slug !in RESERVED_SLUGS

    private val PREFIX_RE = Regex("^[A-Z][A-Z0-9]{0,3}$")

    /** The stored form of a typed prefix, null = invalid (`prefixCases`). */
    fun normalizePrefix(input: String): String? = input.trim().uppercase().takeIf { PREFIX_RE.matches(it) }

    data class SlugHolder(val id: String, val slug: String, val previousSlugs: List<String>)

    /** The board a link's slug names: the one holding it now, else the one
     *  that held it before (`boardSlugCases`). Exact match. */
    fun boardForSlug(slug: String, boards: List<SlugHolder>): String? =
        (boards.firstOrNull { it.slug == slug } ?: boards.firstOrNull { slug in it.previousSlugs })?.id

    data class PrefixHolder(val prefix: String, val previousPrefixes: List<String>)

    private val IDENTIFIER_RE = Regex("^([A-Z][A-Z0-9]*)-(\\d+)$")

    /** An identifier as the boards of ONE team read it today: a previous
     *  prefix becomes the board's current one (`identifierCases`). */
    fun currentIdentifier(identifier: String, boards: List<PrefixHolder>): String {
        val upper = identifier.uppercase()
        val match = IDENTIFIER_RE.matchEntire(upper) ?: return upper
        val (prefix, number) = match.destructured
        if (boards.any { it.prefix == prefix }) return upper
        val board = boards.firstOrNull { prefix in it.previousPrefixes } ?: return upper
        return "${board.prefix}-$number"
    }
}
