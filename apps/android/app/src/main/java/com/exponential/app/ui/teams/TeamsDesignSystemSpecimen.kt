package com.exponential.app.ui.teams

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.DesignSystemEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.Chats
import com.exponential.app.domain.SidebarMenus
import com.exponential.app.domain.SidebarTree
import com.exponential.app.ui.components.PageHeader

// #EXP-2773 (sidebar-tree.json `designSystemRow`): the Teams tab with a team's
// design system rows (the palette glyph, the name, no trailing side), a design
// system row's long-press menu and a member's New list, drawn by the real tree
// and menu sheet over fixed rows (device pictures without a backend).

const val TEAMS_DESIGN_SYSTEM_SPECIMEN_TEST_ID = "teams-design-system-specimen"

/** What the specimen shows over the tree. */
enum class TeamsDesignSystemSpecimenMenu { None, Row, New }

private val TEAM = TeamEntity(id = "t1", name = "Acme", slug = "acme", createdAt = "", updatedAt = "")

private fun board(id: String, name: String, order: Double) = BoardEntity(
    id = id, teamId = "t1", name = name, slug = id, prefix = id.uppercase(), color = "#6366f1", icon = "square-kanban",
    sortOrder = order, createdAt = "", updatedAt = "",
)

private fun system(id: String, name: String) = DesignSystemEntity(id = id, teamId = "t1", name = name)

/** The specimen's tree: two boards, then three design systems by name. */
internal fun teamsDesignSystemSpecimenState(): TeamsState {
    val boards = listOf(board("b1", "Mobile App", 1.0), board("b2", "Website", 2.0))
    val systems = listOf(system("y3", "Zinc"), system("y1", "Acme Brand"), system("y2", "Marketing"))
    val items = SidebarTree.teamItems(
        teamId = TEAM.id,
        boards = boards.map { SidebarTree.Sortable(it.id, it.sortOrder) },
        agents = emptyList(),
        apps = emptyList(),
        sessions = emptyList(),
        entries = emptyList(),
        designSystems = systems.map { SidebarTree.Named(it.id, it.name) },
    )
    val tree = SidebarTree.PhoneTreeTeam(TEAM.id, items, emptyList(), open = true, closedFolders = emptySet())
    val byId: Map<String, TeamTarget> =
        boards.associate { it.id to TeamTarget.Board(it) } + systems.associate { it.id to TeamTarget.DesignSystem(it) }
    val rows = SidebarTree.phoneTreeRows(listOf(tree)).map { row -> TeamTreeRow(row, TEAM, byId[row.id]) }
    return TeamsState(loaded = true, rows = rows, owned = emptySet(), trees = mapOf(TEAM.id to tree))
}

/** The Teams tab's page over [teamsDesignSystemSpecimenState]; [menu] = the
 *  `Acme Brand` row's long-press menu, or a member's New list, up. */
@Composable
fun TeamsDesignSystemSpecimenScreen(menu: TeamsDesignSystemSpecimenMenu = TeamsDesignSystemSpecimenMenu.None) {
    val state = teamsDesignSystemSpecimenState()
    Box(Modifier.fillMaxSize().testTag(TEAMS_DESIGN_SYSTEM_SPECIMEN_TEST_ID)) {
        Column(Modifier.statusBarsPadding()) {
            PageHeader(title = Chats.Copy.HEADERS.getValue("teams"))
            Box(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                TeamsTree(
                    state = state,
                    marks = emptyMap(),
                    onOpen = {},
                    onMenu = {},
                    onRename = { _, _ -> },
                    newMenu = { emptyList() },
                    moreMenu = { emptyList() },
                    onTeamTop = { _, _ -> },
                )
            }
        }
        when (menu) {
            TeamsDesignSystemSpecimenMenu.Row -> {
                val groups = SidebarMenus.phoneMenuGroups(SidebarTree.Kind.DesignSystem.wire).map { group ->
                    group.map { verb ->
                        menuItem(
                            verb,
                            SidebarMenus.COPY.getValue(verb),
                            SidebarMenus.ICONS.getValue(verb),
                            submenu = if (verb == "move") emptyList() else null,
                        )
                    }
                }
                TeamRowMenuSheet(title = "Acme Brand", groups = groups, onDismiss = {})
            }
            TeamsDesignSystemSpecimenMenu.New -> {
                val items = SidebarMenus.newKinds(owner = false).map { kind ->
                    menuItem("new-$kind", SidebarMenus.NEW_COPY.getValue(kind), SidebarMenus.NEW_ICONS.getValue(kind))
                }
                TeamRowMenuSheet(title = TEAM.name, groups = listOf(items), onDismiss = {})
            }
            TeamsDesignSystemSpecimenMenu.None -> Unit
        }
    }
}
