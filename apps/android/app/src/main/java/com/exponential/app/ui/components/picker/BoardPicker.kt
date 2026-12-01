package com.exponential.app.ui.components.picker

import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.parseColor

/**
 * EXP-1029 contract, EXP-1021 implementation — the board picker: every row
 * draws the board's ICON (`BoardIconUi`) and COLOUR, everywhere a board is
 * picked.
 */
data class BoardPickerBoard(
    val id: String,
    val name: String,
    /**
     * Contract `boardIcon`, RESOLVED by the adapter (`toPickerBoard` via
     * `boardIconName`, fallback included); null = no glyph, which only a
     * non-board row such as an optional input's "None" reset carries.
     */
    val icon: String? = null,
    /** The board's hex colour; null = the foreground. */
    val colorHex: String? = null,
    /** #EXP-1832: the board's team (the member's folders are per team); null = no folders. */
    val teamId: String? = null,
    /** #EXP-2125: the team's name, the row's muted description (a search finds
     *  it); set only while the list spans more than one team. */
    val teamName: String? = null,
)

fun boardPickerItems(boards: List<BoardPickerBoard>): List<PickerItem<String>> =
    boards.map { board ->
        PickerItem(
            value = board.id,
            label = board.name,
            // A board row's glyph arrives resolved (`BoardIconUi` owns the
            // fallback rule); this only looks the name up in the registry.
            icon = board.icon?.let { ExpIcons.byName(it) },
            color = board.colorHex?.takeIf { it.isNotBlank() }?.let(::parseColor),
            description = board.teamName,
            keywords = board.teamName?.let { listOf(board.name, it) }.orEmpty(),
        )
    }
