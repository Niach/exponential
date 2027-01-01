package com.exponential.app.widget

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import com.exponential.app.domain.HomeWidgets
import com.exponential.app.ui.components.GlassAlert
import com.exponential.app.ui.components.GlassAlertAction
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.ExponentialTheme
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

@EntryPoint
@InstallIn(SingletonComponent::class)
interface AppWidgetsEntryPoint {
    fun appWidgetsRefresher(): AppWidgetsRefresher
}

internal fun appWidgetsRefresher(context: Context): AppWidgetsRefresher =
    EntryPointAccessors.fromApplication(context.applicationContext, AppWidgetsEntryPoint::class.java).appWidgetsRefresher()

private const val EXTRA_WIDGET = "widgetId"
private const val EXTRA_ACTION = "action"

/** Unique per widget + button, so PendingIntents never merge. */
private fun tapUri(id: Int, action: Int): Uri = Uri.parse("exponential-widget://$id/$action")

/** #VAPP-358: a button of an app's widget, run without opening the app. */
class AppWidgetActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getIntExtra(EXTRA_WIDGET, 0)
        val action = intent.getIntExtra(EXTRA_ACTION, -1)
        if (id == 0 || action < 0) return
        val pending = goAsync()
        scope.launch {
            try {
                appWidgetsRefresher(context).run(id, action, null)
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

        fun intent(context: Context, id: Int, action: Int): Intent =
            Intent(context, AppWidgetActionReceiver::class.java).setData(tapUri(id, action)).putExtra(EXTRA_WIDGET, id).putExtra(EXTRA_ACTION, action)
    }
}

/** #VAPP-358: the typed value of an app's widget, THE alert over the home screen. */
class AppWidgetInputActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val id = intent.getIntExtra(EXTRA_WIDGET, 0)
        val index = intent.getIntExtra(EXTRA_ACTION, -1)
        val refresher = appWidgetsRefresher(this)
        val card = refresher.placedWidget(id)?.answer?.card
        val action = card?.actions?.getOrNull(index)
        if (card == null || action?.input == null) {
            finish()
            return
        }
        val number = action.input.kind == "number"
        setContent {
            ExponentialTheme {
                var value by rememberSaveable { mutableStateOf("") }
                var saving by remember { mutableStateOf(false) }
                var failed by remember { mutableStateOf(false) }
                val scope = rememberCoroutineScope()
                val focus = remember { FocusRequester() }
                val save = {
                    if (!saving && value.isNotBlank()) {
                        saving = true
                        scope.launch {
                            if (refresher.run(id, index, value.trim())) finish()
                            failed = true
                            saving = false
                        }
                    }
                }
                GlassAlert(
                    title = card.title,
                    onDismiss = ::finish,
                    trailing = listOf(
                        GlassAlertAction(label = HomeWidgets.CANCEL, onClick = ::finish),
                        GlassAlertAction(label = action.title, onClick = { save() }, primary = true, enabled = value.isNotBlank(), loading = saving),
                    ),
                ) {
                    // The alert is its own window: the field takes focus and the
                    // keyboard only once that window has them to give.
                    val ready = LocalWindowInfo.current.isWindowFocused
                    val keyboard = LocalSoftwareKeyboardController.current
                    LaunchedEffect(ready) {
                        if (ready && runCatching { focus.requestFocus() }.isSuccess) keyboard?.show()
                    }
                    GlassTextField(
                        value = value,
                        onValueChange = {
                            value = it
                            failed = false
                        },
                        modifier = Modifier.fillMaxWidth().focusRequester(focus),
                        placeholder = action.input.placeholder,
                        trailingIcon = card.unit?.takeIf { number }?.let { unit -> { Text(unit, color = DesignTokens.Palette.MutedForeground) } },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(
                            keyboardType = if (number) KeyboardType.Decimal else KeyboardType.Text,
                            imeAction = ImeAction.Done,
                        ),
                        keyboardActions = KeyboardActions(onDone = { save() }),
                    )
                    if (failed) Text(HomeWidgets.FAILED, color = DesignTokens.Palette.MutedForeground)
                }
            }
        }
    }

    companion object {
        fun intent(context: Context, id: Int, action: Int): Intent =
            Intent(context, AppWidgetInputActivity::class.java)
                .setData(tapUri(id, action))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
                .putExtra(EXTRA_WIDGET, id)
                .putExtra(EXTRA_ACTION, action)
    }
}
