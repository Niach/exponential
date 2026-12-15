package com.exponential.app.ui.styleguide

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
import com.exponential.app.ui.agent.ComposerAttachPicker
import com.exponential.app.ui.agent.PickTeam
import com.exponential.app.ui.agent.TeamsPickBinding
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.picker.AccountPickerOption
import com.exponential.app.ui.session.SessionComposerAccount
import com.exponential.app.ui.session.SessionComposerMenu
import com.exponential.app.ui.session.SteerComposer
import com.exponential.app.ui.theme.AppBackground

const val SessionComposerSpecimenTestId = "session-composer-specimen"

/**
 * #EXP-2763 (`sg_session-composer`): an EXISTING chat's composer, the viewer's
 * Assistant chat in three teams, a draft typed: the box holds the text, `+`
 * and send and NO row under it (owner 2026-12-15: the login is the +
 * menu's Account ›). The Teams pick is bound (as the live chat binds it) and
 * still draws no scope pill.
 */
@Composable
fun SessionComposerSpecimenScreen() {
    val text = "Is the Android release ready to go out today?"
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
            teams = TeamsPickBinding(
                teams = listOf(PickTeam("t1", "Acme", null), PickTeam("t2", "Exponential", null), PickTeam("t3", "Nova", null)),
                picked = null,
                onChange = {},
            ),
        )
    }
    AppBackground {
        Box(Modifier.fillMaxSize().testTag(SessionComposerSpecimenTestId)) {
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
                    pendingImages = emptyList(),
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
