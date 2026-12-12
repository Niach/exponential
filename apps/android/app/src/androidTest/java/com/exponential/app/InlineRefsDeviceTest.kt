package com.exponential.app

import android.graphics.Bitmap
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.ui.styleguide.InlineRefsSpecimenScreen
import com.exponential.app.ui.styleguide.InlineRefsSpecimenTestId
import com.exponential.app.ui.theme.ExponentialTheme
import java.io.File
import org.junit.Rule
import org.junit.Test

/**
 * #EXP-2742 on a device, no backend: THE tokenizer's chips (issue, PR by
 * state, branch, commit, CI, repo, session, mention) in agent prose. With
 * `-e proofShots true` the screen lands in the app's `files/inline-refs-proof/` (and
 * `/data/local/tmp/`).
 */
class InlineRefsDeviceTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun everyChipKindPaints() {
        compose.setContent {
            ExponentialTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
                    InlineRefsSpecimenScreen()
                }
            }
        }
        compose.waitForIdle()
        compose.waitUntil(10_000) { compose.onAllNodes(hasTestTag(InlineRefsSpecimenTestId)).fetchSemanticsNodes().isNotEmpty() }
        compose.waitForIdle()
        proof("inline-refs")
    }

    private fun proof(name: String) {
        if (InstrumentationRegistry.getArguments().getString("proofShots") != "true") return
        Thread.sleep(1_200)
        val bitmap = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot() ?: return
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val dir = File(context.filesDir, "inline-refs-proof").apply { mkdirs() }
        File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        // The run uninstalls the app: a copy the shell user keeps.
        val shell = InstrumentationRegistry.getInstrumentation().uiAutomation
            .executeShellCommand("screencap -p /data/local/tmp/$name.png")
        android.os.ParcelFileDescriptor.AutoCloseInputStream(shell).use { it.readBytes() }
    }
}
