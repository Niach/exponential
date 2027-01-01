package com.exponential.app.ui.styleguide

import android.graphics.Bitmap
import android.net.Uri
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.ComposerAddFileChoice
import com.exponential.app.domain.ComposerMenuSurface
import com.exponential.app.domain.MAX_STEER_ATTACHMENTS
import com.exponential.app.domain.PendingAttachment
import java.io.ByteArrayOutputStream
import com.exponential.app.ui.agent.ComposerAttachPicker
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.picker.AccountPickerOption
import com.exponential.app.ui.session.SessionComposerAccount
import com.exponential.app.ui.session.SessionComposerMenu
import com.exponential.app.ui.session.SteerComposer
import com.exponential.app.ui.theme.AppBackground

const val SessionComposerSpecimenTestId = "session-composer-specimen"
const val ComposerAttachmentsSpecimenTestId = "composer-attachments-specimen"

/**
 * #EXP-2900 (`sg_composer-attachments`): the same composer holding the most
 * one message carries, [MAX_STEER_ATTACHMENTS] (23 pictures, then 2 files),
 * in THE pending strip: it scrolls sideways inside the box, the field and
 * send stay where they are.
 */
@Composable
fun ComposerAttachmentsSpecimenScreen() {
    val pending = remember {
        val hues = listOf(0xFF6366F1, 0xFF0EA5E9, 0xFF10B981, 0xFFF59E0B, 0xFFEF4444, 0xFFA855F7).map { it.toInt() }
        val pictures = (0 until MAX_STEER_ATTACHMENTS - 2).map { index ->
            val bitmap = Bitmap.createBitmap(96, 96, Bitmap.Config.ARGB_8888).apply { eraseColor(hues[index % hues.size]) }
            val bytes = ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
            PendingAttachment(Uri.parse("specimen://picture/$index"), bytes, "screenshot-${index + 1}.png", "image/png", isImage = true)
        }
        val files = listOf("spec.pdf" to "application/pdf", "logs.txt" to "text/plain").map { (name, type) ->
            PendingAttachment(Uri.parse("specimen://file/$name"), ByteArray(1), name, type, isImage = false)
        }
        pictures + files
    }
    SessionComposerSpecimenScreen(
        text = "Compare these screenshots with the designs",
        pending = pending,
        testId = ComposerAttachmentsSpecimenTestId,
    )
}

/**
 * #EXP-2763 (`sg_session-composer`): an EXISTING chat's composer, the viewer's
 * Assistant chat in three teams, a draft typed: the box holds the text, `+`
 * and send and NO row under it (owner 2026-12-15: the login is the +
 * menu's Account ›). The Teams pick is bound (as the live chat binds it) and
 * still draws no scope pill.
 */
@Composable
fun SessionComposerSpecimenScreen(
    text: String = "Is the Android release ready to go out today?",
    pending: List<PendingAttachment> = emptyList(),
    testId: String = SessionComposerSpecimenTestId,
) {
    var field by remember { mutableStateOf(TextFieldValue(text, TextRange(text.length))) }
    val attach = remember { ComposerAttachPicker(ComposerAddFileChoice.visible(hasCamera = true)) {} }
    val menu = remember {
        SessionComposerMenu(
            agent = DEFAULT_AGENT,
            effort = "",
            computerUse = false,
            canComputerUse = false,
            mcpServers = emptyList(),
            mcpServerIds = emptyList(),
            issues = emptyList(),
            readOnly = false,
            onConfigure = {},
            surface = ComposerMenuSurface.Agent,
            account = SessionComposerAccount(
                options = listOf(AccountPickerOption(key = "claude:p1", agent = "claude", email = "alex@acme.dev")),
                value = "claude:p1",
                onPick = {},
            ),
        )
    }
    AppBackground {
        Box(Modifier.fillMaxSize().testTag(testId)) {
            Column(Modifier.fillMaxSize().statusBarsPadding()) {
                PageHeader(title = "Assistant", buttons = false, actions = null)
            }
            Column(
                Modifier.align(Alignment.BottomCenter).fillMaxWidth().navigationBarsPadding().imePadding().padding(bottom = 16.dp),
            ) {
                SteerComposer(
                    value = field,
                    onValueChange = { field = it },
                    onValueRewrite = { field = it },
                    pendingImages = pending,
                    sending = false,
                    live = true,
                    working = false,
                    onInterrupt = {},
                    expanded = true,
                    onExpandedChange = {},
                    attach = attach,
                    menu = menu,
                    onRemoveImage = {},
                    onSend = {},
                    model = "opus",
                    modelPickable = true,
                    onPickModel = {},
                    contextPercent = 12,
                    hasUsage = true,
                    onOpenUsage = {},
                    trailing = null,
                )
            }
        }
    }
}
