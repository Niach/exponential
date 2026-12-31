package com.exponential.app.widget

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Context
import android.util.Log
import android.util.TypedValue
import android.view.View
import android.widget.RemoteViews
import androidx.compose.ui.graphics.toArgb
import com.exponential.app.MainActivity
import com.exponential.app.R
import com.exponential.app.data.api.AppWidgetAnswer
import com.exponential.app.data.api.AppWidgetRef
import com.exponential.app.data.api.AppWidgetsApi
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.perAccountQuery
import com.exponential.app.data.push.PushDeepLinks
import com.exponential.app.domain.HomeWidgets
import com.exponential.app.domain.InboxRoute
import com.exponential.app.domain.WidgetLinks
import com.exponential.app.ui.components.boardIconName
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.parseColor
import com.exponential.app.ui.theme.DesignTokens
import dagger.hilt.android.qualifiers.ApplicationContext
import java.time.LocalDate
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** An app's widget as placed on a home screen, with its last card. */
@Serializable
internal data class PlacedAppWidget(
    val accountId: String,
    val appId: String,
    val name: String,
    val answer: AppWidgetAnswer? = null,
    /** The app no longer offers it, or the member lost the app. */
    val gone: Boolean = false,
)

/**
 * #VAPP-358 (home-widgets.json APP): the App widget's data and drawing. The
 * server computes the card (`apps.widgets.read`); the last one is kept per
 * widget, so offline and a cold process draw it. Read again when the app's
 * synced records change, on the periodic update, after midnight and after a
 * tap, whose answer IS the new card.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@Singleton
class AppWidgetsRefresher @Inject constructor(
    @ApplicationContext private val context: Context,
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
    private val api: AppWidgetsApi,
) {
    private enum class Tap { Running, Failed }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val json = Json { ignoreUnknownKeys = true }
    private val taps = ConcurrentHashMap<Int, Tap>()
    private val placed = MutableStateFlow(false)

    private val day = flow {
        while (true) {
            emit(LocalDate.now().toString())
            delay(60_000)
        }
    }.distinctUntilChanged()

    fun start() {
        placed.value = ids().isNotEmpty()
        scope.launch {
            placed.flatMapLatest { on ->
                if (on) combine(perAccountQuery(auth, holder) { it.appRecordDao().observeStamps() }, day) { stamps, today -> stamps to today } else emptyFlow()
            }
                .distinctUntilChanged()
                .conflate()
                .collect {
                    refresh(ids())
                    delay(THROTTLE_MS)
                }
        }
    }

    private fun ids(): IntArray = runCatching {
        AppWidgetManager.getInstance(context).getAppWidgetIds(ComponentName(context, AppWidgetProviderApp::class.java))
    }.getOrDefault(IntArray(0))

    /** A provider update: the last card at once, then a fresh one; [done] ends the broadcast. */
    fun update(ids: IntArray, done: () -> Unit) {
        draw(ids)
        scope.launch {
            try {
                withTimeoutOrNull(TIMEOUT_MS) { refresh(ids) }
            } finally {
                done()
            }
        }
    }

    internal fun placedWidget(id: Int): PlacedAppWidget? =
        HomeWidgetPrefs.app(context, id)?.let { runCatching { json.decodeFromString(PlacedAppWidget.serializer(), it) }.getOrNull() }

    private fun store(id: Int, widget: PlacedAppWidget) =
        HomeWidgetPrefs.setApp(context, id, json.encodeToString(PlacedAppWidget.serializer(), widget))

    /** The pick made when the widget is added. */
    fun place(id: Int, accountId: String, ref: AppWidgetRef) {
        store(id, PlacedAppWidget(accountId, ref.appId, ref.name))
        draw(intArrayOf(id))
        scope.launch { refresh(intArrayOf(id)) }
    }

    private suspend fun refresh(ids: IntArray) {
        val byAccount = ids.toList().mapNotNull { id -> placedWidget(id)?.let { id to it } }.groupBy { it.second.accountId }
        for ((accountId, widgets) in byAccount) {
            for (part in widgets.chunked(AppWidgetsApi.READ_MAX)) {
                val answers = try {
                    api.read(accountId, part.map { (_, w) -> AppWidgetRef(w.appId, w.name) })
                } catch (err: CancellationException) {
                    throw err
                } catch (err: Throwable) {
                    // Offline, signed out: the last card stays.
                    Log.w(TAG, "app widgets read failed: ${err.javaClass.simpleName}")
                    continue
                }
                part.forEachIndexed { index, (id, before) ->
                    // A tap in flight answers the newer card; a pick made meanwhile wins.
                    val now = placedWidget(id)
                    if (taps[id] == Tap.Running || now?.appId != before.appId || now.name != before.name) return@forEachIndexed
                    val answer = answers.getOrNull(index)
                    store(id, before.copy(answer = answer, gone = answer == null))
                    taps.remove(id)
                    draw(intArrayOf(id))
                }
            }
        }
    }

    /** One tap on a button ([value] = what was typed); false = not saved. */
    suspend fun run(id: Int, action: Int, value: String?): Boolean {
        val widget = placedWidget(id) ?: return false
        val title = widget.answer?.card?.actions?.getOrNull(action)?.title ?: return false
        if (taps.put(id, Tap.Running) == Tap.Running) return false
        draw(intArrayOf(id))
        val answer = try {
            withTimeoutOrNull(TIMEOUT_MS) {
                api.run(widget.accountId, AppWidgetRef(widget.appId, widget.name), action, title, UUID.randomUUID().toString(), value)
            }
        } catch (err: CancellationException) {
            taps[id] = Tap.Failed
            throw err
        } catch (err: Throwable) {
            Log.w(TAG, "app widget action failed: ${err.javaClass.simpleName}")
            null
        }
        if (answer != null) {
            store(id, widget.copy(answer = answer, gone = false))
            taps.remove(id)
        } else {
            taps[id] = Tap.Failed
        }
        draw(intArrayOf(id))
        return answer != null
    }

    fun draw(ids: IntArray) {
        placed.value = ids().isNotEmpty()
        val manager = AppWidgetManager.getInstance(context)
        ids.forEach { id ->
            val options = manager.getAppWidgetOptions(id)
            val small = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 0) < MEDIUM_MIN_WIDTH_DP
            runCatching { views(id, placedWidget(id), small, taps[id]) }
                .onFailure { Log.w(TAG, "app widget draw failed", it) }
                .getOrNull()?.let { manager.updateAppWidget(id, it) }
        }
    }

    /** [answer] drawn exactly as a placed widget is (`HomeWidgetPictureTest`). */
    internal fun preview(answer: AppWidgetAnswer, small: Boolean, failed: Boolean = false): RemoteViews =
        views(0, PlacedAppWidget("", answer.appId, answer.name, answer), small, if (failed) Tap.Failed else null)

    // ---- drawing (home_widget.xml's card and header, the value under it) ----

    private fun views(id: Int, widget: PlacedAppWidget?, small: Boolean, tap: Tap?): RemoteViews {
        val root = RemoteViews(context.packageName, R.layout.home_widget)
        root.removeAllViews(R.id.home_widget_rows)
        root.setTextViewText(R.id.home_widget_count, "")
        val answer = widget?.answer
        val userId = widget?.let { w -> auth.accounts.value.firstOrNull { it.id == w.accountId }?.userId }
        val open = widget?.let {
            PushDeepLinks.uri(PushDeepLinks.Target.App(InboxRoute.AppTarget(it.appId, answer?.screen, answer?.params.orEmpty())), userId)
        } ?: WidgetLinks.HOME
        root.setOnClickPendingIntent(R.id.home_widget_root, pendingOpen(id, open))
        root.setViewPadding(R.id.home_widget_root, px(HomeWidgets.LOOK_PADDING), px(HomeWidgets.LOOK_PADDING), px(HomeWidgets.LOOK_PADDING), px(HomeWidgets.LOOK_PADDING))
        if (widget == null || widget.gone || answer == null) {
            root.setViewVisibility(R.id.home_widget_header, View.GONE)
            root.setViewVisibility(R.id.home_widget_rows, View.GONE)
            root.setViewVisibility(R.id.home_widget_empty, View.VISIBLE)
            // Placed a moment ago, the first read on its way: an empty card.
            root.setTextViewText(R.id.home_widget_empty, if (widget != null && !widget.gone) "" else HomeWidgets.GONE)
            return root
        }
        val layout = HomeWidgets.appWidget(answer.card, small, failed = tap == Tap.Failed)
        root.setViewVisibility(R.id.home_widget_header, View.VISIBLE)
        root.setViewVisibility(R.id.home_widget_rows, View.VISIBLE)
        root.setViewVisibility(R.id.home_widget_empty, View.GONE)
        root.setTextViewText(R.id.home_widget_title, layout.title)
        val tint = layout.color?.let { runCatching { parseColor(it) }.getOrNull() } ?: DesignTokens.WidgetInk.MutedForeground
        ExpIcons.byName(boardIconName(layout.icon, null))?.let {
            root.setImageViewBitmap(R.id.home_widget_glyph, WidgetGlyphs.bitmap(it, tint, px(HomeWidgets.LOOK_GLYPH)))
        }
        val body = RemoteViews(context.packageName, if (small) R.layout.home_widget_app_small else R.layout.home_widget_app_medium)
        body.setTextViewText(R.id.home_widget_app_value, layout.value)
        body.setTextViewText(R.id.home_widget_app_label, layout.label.orEmpty())
        body.setViewVisibility(R.id.home_widget_app_label, if (layout.label == null) View.GONE else View.VISIBLE)
        body.removeAllViews(R.id.home_widget_app_buttons)
        val busy = tap == Tap.Running
        // The faces stay where `look` puts them; each one's tap area takes half the gap to the
        // next, or, standing alone, what makes it TAP_ALONE_DP tall. It reaches into the card's
        // own padding, so that gives way at the bottom.
        val hasButtons = layout.buttons.isNotEmpty() || layout.logged != null
        val alone = layout.buttons.size <= 1
        val tapPadding = if (alone) (TAP_ALONE_DP - HomeWidgets.LOOK_BUTTON_HEIGHT) / 2 else HomeWidgets.LOOK_BUTTON_GAP / 2
        val below = if (!small) HomeWidgets.LOOK_BUTTON_GAP / 2 else if (hasButtons) tapPadding else 0
        root.setViewPadding(
            R.id.home_widget_root,
            px(HomeWidgets.LOOK_PADDING), px(HomeWidgets.LOOK_PADDING), px(HomeWidgets.LOOK_PADDING), px(HomeWidgets.LOOK_PADDING - below),
        )
        if (small && hasButtons) body.setViewPadding(R.id.home_widget_app_text, 0, 0, 0, px(HomeWidgets.LOOK_BUTTON_HEIGHT + tapPadding))
        layout.buttons.forEach { button ->
            val view = button(button.title, button.primary, busy, tapPadding)
            if (!busy && id != 0) view.setOnClickPendingIntent(R.id.home_widget_app_button_tap, pendingTap(id, button))
            body.addView(R.id.home_widget_app_buttons, view)
        }
        layout.logged?.let { logged ->
            val view = button(logged, primary = false, dimmed = false, tapPadding)
            ExpIcons.byConcept(HomeWidgets.ICON_LOGGED)?.let {
                view.setImageViewBitmap(R.id.home_widget_app_button_glyph, WidgetGlyphs.bitmap(it, DesignTokens.WidgetInk.SecondaryForeground, px(HomeWidgets.LOOK_GLYPH)))
                view.setViewVisibility(R.id.home_widget_app_button_glyph, View.VISIBLE)
            }
            body.addView(R.id.home_widget_app_buttons, view)
        }
        body.setViewVisibility(R.id.home_widget_app_buttons, if (hasButtons) View.VISIBLE else View.GONE)
        root.addView(R.id.home_widget_rows, body)
        return root
    }

    private fun button(title: String, primary: Boolean, dimmed: Boolean, tapPadding: Int): RemoteViews {
        val view = RemoteViews(context.packageName, R.layout.home_widget_app_button)
        view.setViewPadding(R.id.home_widget_app_button_tap, 0, px(tapPadding), 0, px(tapPadding))
        view.setInt(R.id.home_widget_app_button, "setBackgroundResource", if (primary) R.drawable.home_widget_button_primary else R.drawable.home_widget_button_secondary)
        view.setTextViewText(R.id.home_widget_app_button_title, title)
        val color = if (primary) DesignTokens.WidgetInk.PrimaryForeground else DesignTokens.WidgetInk.SecondaryForeground
        view.setTextColor(R.id.home_widget_app_button_title, (if (dimmed) color.copy(alpha = DIMMED) else color).toArgb())
        return view
    }

    private fun pendingOpen(id: Int, url: String): PendingIntent = PendingIntent.getActivity(
        context,
        id * 100,
        MainActivity.widgetIntent(context, url),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    /** A button: the action at once, or the small input over the home screen. */
    private fun pendingTap(id: Int, button: HomeWidgets.AppButton): PendingIntent {
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val request = id * 100 + button.index + 1
        return if (button.typed) {
            PendingIntent.getActivity(context, request, AppWidgetInputActivity.intent(context, id, button.index), flags)
        } else {
            PendingIntent.getBroadcast(context, request, AppWidgetActionReceiver.intent(context, id, button.index), flags)
        }
    }

    private fun px(dp: Int): Int =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, dp.toFloat(), context.resources.displayMetrics).toInt()

    private companion object {
        const val TAG = "AppWidgets"
        const val THROTTLE_MS = 1_500L
        /** Inside a broadcast's window (NotificationActionReceiver). */
        const val TIMEOUT_MS = 9_000L
        /** From three cells the buttons stand beside the value. */
        const val MEDIUM_MIN_WIDTH_DP = 250
        const val DIMMED = 0.5f
        /** A lone button's tap area; stacked ones share the gap between their faces. */
        const val TAP_ALONE_DP = 48
    }
}
