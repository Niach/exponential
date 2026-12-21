package com.exponential.app.widget

import android.appwidget.AppWidgetManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.exponential.app.data.api.AppWidgetOffer
import com.exponential.app.data.api.AppWidgetRef
import com.exponential.app.data.api.AppWidgetsApi
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.db.allAccountsQuery
import com.exponential.app.domain.HomeWidgets
import com.exponential.app.ui.components.boardIconName
import com.exponential.app.ui.components.picker.BoardPickerBoard
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.ui.components.picker.boardPickerItems
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.parseColor
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.ExponentialTheme
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent

@EntryPoint
@InstallIn(SingletonComponent::class)
interface HomeWidgetConfigEntryPoint {
    fun authRepository(): AuthRepository
    fun databaseHolder(): DatabaseHolder
    fun appWidgetsApi(): AppWidgetsApi
}

/**
 * #EXP-1830 (home-widgets.json): the pick when a widget is added (or
 * reconfigured): THE picker sheet over the app background, no new look.
 * `board` = one board of the ACTIVE account in sidebar order; `my-issues` =
 * its teams, several (none = every team). Dismissing saves the pick.
 */
abstract class HomeWidgetConfigActivity(private val kind: HomeWidgetKind) : ComponentActivity() {
    private var widgetId = AppWidgetManager.INVALID_APPWIDGET_ID

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        widgetId = intent?.extras?.getInt(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
            ?: AppWidgetManager.INVALID_APPWIDGET_ID
        setResult(RESULT_CANCELED, result())
        if (widgetId == AppWidgetManager.INVALID_APPWIDGET_ID) {
            finish()
            return
        }
        val entry = EntryPointAccessors.fromApplication(applicationContext, HomeWidgetConfigEntryPoint::class.java)
        // #EXP-2782 (no active account): every signed-in server's boards and teams.
        val boards = allAccountsQuery(entry.authRepository(), entry.databaseHolder()) { it.boardDao().observeAll() }
        val teams = allAccountsQuery(entry.authRepository(), entry.databaseHolder()) { it.teamDao().observeAll() }
        setContent {
            ExponentialTheme {
                AppBackground {
                    Box(Modifier.fillMaxSize()) {
                        val boardRows by boards.collectAsState(initial = emptyList())
                        val teamRows by teams.collectAsState(initial = emptyList())
                        when (kind) {
                            HomeWidgetKind.Board -> BoardPick(boardRows, teamRows)
                            HomeWidgetKind.MyIssues -> TeamsPick(teamRows)
                            HomeWidgetKind.NeedsYou -> Unit
                            HomeWidgetKind.App -> AppPick(entry)
                        }
                    }
                }
            }
        }
    }

    @Composable
    private fun BoardPick(boards: List<BoardEntity>, teams: List<TeamEntity>) {
        val teamRank = teams.sortedBy { it.name.lowercase() }.withIndex().associate { (i, t) -> t.id to i }
        val ordered = boards.filter { it.deletedAt == null }.sortedWith(
            compareBy<BoardEntity> { teamRank[it.teamId] ?: Int.MAX_VALUE }.thenBy { it.sortOrder }.thenBy { it.id },
        )
        var value by remember { mutableStateOf(HomeWidgetPrefs.board(this, widgetId)) }
        Picker(
            items = boardPickerItems(
                ordered.map { BoardPickerBoard(it.id, it.name, boardIconName(it.icon, it.repositoryId), it.color) },
            ),
            mode = PickerMode.Single,
            value = setOfNotNull(value),
            onChange = { picked ->
                picked.firstOrNull()?.let {
                    value = it
                    HomeWidgetPrefs.setBoard(this, widgetId, it)
                }
            },
            search = true,
            title = getString(com.exponential.app.R.string.home_widget_pick_board),
            emptyText = HomeWidgets.EMPTY_ISSUES,
            open = true,
            onOpenChange = { open -> if (!open) save() },
        )
    }

    @Composable
    private fun TeamsPick(teams: List<TeamEntity>) {
        var value by remember { mutableStateOf(HomeWidgetPrefs.teams(this, widgetId).toSet()) }
        Picker(
            items = teams.sortedBy { it.name.lowercase() }.map { PickerItem(value = it.id, label = it.name) },
            mode = PickerMode.Multi,
            value = value,
            onChange = { picked ->
                value = picked
                HomeWidgetPrefs.setTeams(this, widgetId, picked.toList())
            },
            title = getString(com.exponential.app.R.string.home_widget_pick_teams),
            open = true,
            onOpenChange = { open -> if (!open) save() },
        )
    }

    /** #VAPP-358: the widgets every signed-in server's apps offer; dismissing
     *  without a pick places nothing. */
    @Composable
    private fun AppPick(entry: HomeWidgetConfigEntryPoint) {
        var offers by remember { mutableStateOf<List<Pair<String, AppWidgetOffer>>>(emptyList()) }
        var loading by remember { mutableStateOf(true) }
        LaunchedEffect(Unit) {
            offers = entry.authRepository().accounts.value.filter { it.token != null }.flatMap { account ->
                runCatching { entry.appWidgetsApi().list(account.id) }.getOrDefault(emptyList()).map { account.id to it }
            }
            loading = false
        }
        val refresher = appWidgetsRefresher(this)
        fun key(accountId: String, appId: String, name: String) = "$accountId/$appId/$name"
        val placed = remember { refresher.placedWidget(widgetId)?.let { key(it.accountId, it.appId, it.name) } }
        Picker(
            items = offers.map { (accountId, offer) ->
                PickerItem(
                    value = key(accountId, offer.appId, offer.name),
                    label = offer.title,
                    icon = ExpIcons.byName(boardIconName(offer.icon, null)),
                    color = offer.color?.let { runCatching { parseColor(it) }.getOrNull() },
                    description = offer.appName,
                )
            },
            mode = PickerMode.Single,
            value = setOfNotNull(placed),
            onChange = { picked ->
                offers.firstOrNull { (accountId, offer) -> key(accountId, offer.appId, offer.name) in picked }?.let { (accountId, offer) ->
                    refresher.place(widgetId, accountId, AppWidgetRef(offer.appId, offer.name))
                    save()
                }
            },
            search = offers.size > 8,
            title = getString(com.exponential.app.R.string.home_widget_pick_app),
            emptyText = if (loading) "" else HomeWidgets.EMPTY_APPS,
            open = true,
            onOpenChange = { open -> if (!open) { if (placed != null) save() else finish() } },
        )
    }

    private fun save() {
        homeWidgetsRefresher(this).draw(kind, intArrayOf(widgetId))
        setResult(RESULT_OK, result())
        finish()
    }

    private fun result() = Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widgetId)
}

class BoardWidgetConfigActivity : HomeWidgetConfigActivity(HomeWidgetKind.Board)

class MyIssuesWidgetConfigActivity : HomeWidgetConfigActivity(HomeWidgetKind.MyIssues)

class AppWidgetConfigActivity : HomeWidgetConfigActivity(HomeWidgetKind.App)
