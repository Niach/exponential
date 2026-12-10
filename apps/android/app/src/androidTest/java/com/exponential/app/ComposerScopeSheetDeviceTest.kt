package com.exponential.app

import android.content.Context
import android.graphics.Bitmap
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.domain.ScopePicker
import com.exponential.app.domain.TeamsPick
import com.exponential.app.ui.agent.AgentComposer
import com.exponential.app.ui.agent.ComposerContextRowView
import com.exponential.app.ui.agent.ComposerScopePill
import com.exponential.app.ui.agent.PickTeam
import com.exponential.app.ui.agent.TeamsPickBinding
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import org.junit.Rule
import org.junit.Test

/**
 * #EXP-2625 (select-picker.json `sheetCases`, scope-picker.json `select`) on a
 * device, no backend: the Assistant composer's scope pill is the genUI Select;
 * a tap on a phone opens the core's BOTTOM SHEET over the whole window
 * (presets, the hairline, avatar rows, Done), never the M3 anchored menu.
 * With `-e proofShots true` the open sheet lands in the app's
 * `files/scope-sheet/`.
 */
class ComposerScopeSheetDeviceTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private val context: Context get() = InstrumentationRegistry.getInstrumentation().targetContext

    private fun shot(name: String) {
        compose.waitForIdle()
        if (InstrumentationRegistry.getArguments().getString("proofShots") != "true") return
        Thread.sleep(900)
        val bitmap = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot() ?: return
        val dir = File(context.filesDir, "scope-sheet").apply { mkdirs() }
        File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private val teams = listOf(
        PickTeam("t-e", "Exponential", null),
        PickTeam("t-a", "Acme", null),
        PickTeam("t-m", "Methode 5", null),
    )

    @Test
    fun thePillOpensTheCoreSheetOverTheWindow() {
        val binding = TeamsPickBinding(
            teams = teams,
            picked = null,
            onChange = {},
            owner = TeamsPick.Owner.Assistant,
            current = "t-e",
        )
        mount(binding)
        shot("android-scope-pill")
        compose.onNodeWithTag(ScopePicker.TEST_ID_PILL, useUnmergedTree = true).performClick()
        // The sheet's preset row, painted by the core in its own window.
        compose.waitUntil(10_000) {
            compose.onAllNodes(hasText("Only Exponential", substring = true), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        }
        shot("android-scope-select-sheet")
    }

    /**
     * scope-picker.json `select` REASON: a single pick still on its resolved
     * default shows the reason hint as the picked row's muted description
     * (`Last used`) in the sheet, over the theme's scrim (the composer
     * visible through it), never a separate hint beside the trigger.
     */
    @Test
    fun aResolvedDefaultShowsItsReasonOnThePickedRow() {
        val binding = TeamsPickBinding(
            teams = teams,
            picked = listOf("t-e"),
            onChange = {},
            owner = TeamsPick.Owner.Home,
            resolved = ScopePicker.Default(teamId = "t-e", reason = "recent"),
        )
        mount(binding, composerOnTop = true)
        compose.onNodeWithTag(ScopePicker.TEST_ID_PILL, useUnmergedTree = true).performClick()
        compose.waitUntil(10_000) {
            compose.onAllNodes(hasText("Last used", substring = true), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        }
        shot("android-scope-select-scrim")
    }

    /** [composerOnTop]: the composer above the sheet, visible through its scrim. */
    private fun mount(binding: TeamsPickBinding, composerOnTop: Boolean = false) {
        compose.runOnUiThread {
            compose.activity.setContent {
                ExponentialTheme {
                    CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
                        AppBackground {
                            Column(Modifier.fillMaxSize().statusBarsPadding().padding(16.dp)) {
                                if (!composerOnTop) Box(Modifier.weight(1f))
                                AgentComposer(
                                    value = TextFieldValue(""),
                                    onValueChange = {},
                                    onValueRewrite = {},
                                    fieldModifier = Modifier,
                                    placeholder = "Message the Assistant",
                                    pendingImages = emptyList(),
                                    imageError = null,
                                    sending = false,
                                    onOpenMenu = {},
                                    onRemoveImage = {},
                                    submitLabel = "Send",
                                    canSubmit = false,
                                    onSubmit = {},
                                )
                                // #EXP-2668: the scope pill sits in the context row under the card.
                                ComposerContextRowView(
                                    start = { ComposerScopePill(binding, enabled = true, subtle = true) },
                                    device = null,
                                    account = null,
                                )
                                if (composerOnTop) Box(Modifier.weight(1f))
                            }
                        }
                    }
                }
            }
        }
        compose.waitForIdle()
    }
}
