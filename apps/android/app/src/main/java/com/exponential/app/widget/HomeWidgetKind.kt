package com.exponential.app.widget

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.os.Bundle
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent

/**
 * #EXP-1830 (home-widgets.json `kinds`): the four home screen widgets. Each
 * provider only asks [HomeWidgetsRefresher] to draw; the refresher owns the
 * data (the active account's database, in-process) and the RemoteViews.
 */
enum class HomeWidgetKind(val wire: String) {
    Board("board"),
    MyIssues("my-issues"),
    NeedsYou("needs-you"),
    App("app"),
    ;

    fun providerClass(): Class<out AppWidgetProvider> = when (this) {
        Board -> BoardWidgetProvider::class.java
        MyIssues -> MyIssuesWidgetProvider::class.java
        NeedsYou -> NeedsYouWidgetProvider::class.java
        App -> AppWidgetProviderApp::class.java
    }
}

@EntryPoint
@InstallIn(SingletonComponent::class)
interface HomeWidgetsEntryPoint {
    fun homeWidgetsRefresher(): HomeWidgetsRefresher
}

internal fun homeWidgetsRefresher(context: Context): HomeWidgetsRefresher =
    EntryPointAccessors.fromApplication(context.applicationContext, HomeWidgetsEntryPoint::class.java)
        .homeWidgetsRefresher()

/** The shared provider: every system callback = draw these ids again. */
abstract class HomeWidgetProvider(private val kind: HomeWidgetKind) : AppWidgetProvider() {
    // #EXP-2760: the periodic update waits for the first read, the process
    // kept alive meanwhile (goAsync), instead of drawing stale or no data.
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        val pending = goAsync()
        homeWidgetsRefresher(context).update(kind, ids) { pending.finish() }
    }

    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) {
        homeWidgetsRefresher(context).draw(kind, intArrayOf(id))
    }

    override fun onDeleted(context: Context, ids: IntArray) {
        ids.forEach { HomeWidgetPrefs.clear(context, it) }
        homeWidgetsRefresher(context).refreshPlaced()
    }

    // #ERR-23: the last widget of this kind left: the reads stop when none is placed.
    override fun onDisabled(context: Context) {
        homeWidgetsRefresher(context).refreshPlaced()
    }
}

class BoardWidgetProvider : HomeWidgetProvider(HomeWidgetKind.Board)

class MyIssuesWidgetProvider : HomeWidgetProvider(HomeWidgetKind.MyIssues)

class NeedsYouWidgetProvider : HomeWidgetProvider(HomeWidgetKind.NeedsYou)

/** #VAPP-358: an app's widget. */
class AppWidgetProviderApp : HomeWidgetProvider(HomeWidgetKind.App)

/** A widget's pick (home-widgets.json: the board, the teams), per widget id. */
object HomeWidgetPrefs {
    private const val PREFS = "home_widgets"

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun board(context: Context, id: Int): String? = prefs(context).getString("board:$id", null)

    fun setBoard(context: Context, id: Int, boardId: String) {
        prefs(context).edit().putString("board:$id", boardId).apply()
    }

    /** None picked = every team. */
    fun teams(context: Context, id: Int): List<String> =
        prefs(context).getString("teams:$id", null)?.split(',')?.filter { it.isNotEmpty() }.orEmpty()

    fun setTeams(context: Context, id: Int, teamIds: List<String>) {
        prefs(context).edit().putString("teams:$id", teamIds.joinToString(",")).apply()
    }

    /** #VAPP-358: the app widget placed as [id], with its last card (JSON). */
    fun app(context: Context, id: Int): String? = prefs(context).getString("app:$id", null)

    fun setApp(context: Context, id: Int, placed: String) {
        prefs(context).edit().putString("app:$id", placed).apply()
    }

    /** #ERR-59: the sessions [accountId]'s Needs you rows came from at the last read ([waitingSessionIds]); null = never read. */
    fun waiting(context: Context, accountId: String): Set<String>? = prefs(context).getStringSet("waiting:$accountId", null)?.toSet()

    fun setWaiting(context: Context, accountId: String, ids: Set<String>) {
        if (waiting(context, accountId) != ids) prefs(context).edit().putStringSet("waiting:$accountId", ids).apply()
    }

    fun forgetWaiting(context: Context) {
        val prefs = prefs(context)
        val kept = prefs.all.keys.filter { it.startsWith("waiting:") }
        if (kept.isNotEmpty()) prefs.edit().apply { kept.forEach(::remove) }.apply()
    }

    fun clear(context: Context, id: Int) {
        prefs(context).edit().remove("app:$id").remove("board:$id").remove("teams:$id").apply()
    }
}
