package com.exponential.app.ui.settings

import com.exponential.app.ui.components.SettingsBand
import com.exponential.app.ui.components.SettingsChrome
import com.exponential.app.ui.components.SettingsFilterRow
import com.exponential.app.ui.components.settingsRowShown

import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.domain.EmptyStateCopy
import android.net.Uri
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.exponential.app.R
import com.exponential.app.data.api.SignInMethodsDto
import com.exponential.app.data.api.SignInPasskeyDto
import com.exponential.app.data.api.SignInProviderDto
import com.exponential.app.data.api.canRemovePasskey
import com.exponential.app.data.api.canUnlink
import com.exponential.app.domain.WireTimestamps
import com.exponential.app.domain.StepUp
import com.exponential.app.ui.auth.findActivity
import com.exponential.app.ui.components.FieldError
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.GlassSheetDefaults
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SheetPrimaryAction
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.flatRow
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.components.PromptAlert
import com.exponential.app.domain.Prompts

/**
 * EXP-1126: Settings › server › Sign-in methods (web `SignInMethodsSection` +
 * `PasskeysSection` twin). ONE list of every way into the account — the code to
 * the primary email (changeable), the instance's providers with Link/Unlink,
 * a password row while one is set — then the passkeys band. Natives list and
 * add (EXP-1554, the platform authenticator) and remove passkeys. Every call names [accountId]
 * (the screen may show a non-active account).
 */
@Composable
fun SignInMethodsSection(accountId: String, viewModel: ServerDetailViewModel) {
    val context = LocalContext.current
    var unlinkTarget by remember { mutableStateOf<SignInProviderDto?>(null) }
    var passkeyTarget by remember { mutableStateOf<SignInPasskeyDto?>(null) }

    SettingsBand(Modifier.fillMaxWidth()) {
        SectionHeader("Sign-in methods")
        when (val state = viewModel.methods) {
            // EXP-1275: the first load is skeleton rows in the method row's
            // geometry; a failed one leaves the section empty (FEED-79: the
            // VM's failure toast says why).
            SignInMethodsState.Loading -> SettingsChrome { SkeletonRows(rowHeight = 56.dp) }
            SignInMethodsState.Error -> Unit
            is SignInMethodsState.Ready -> {
                val methods = state.methods
                EmailCodeRow(methods, onChange = { viewModel.openChangeEmail() })
                // EXP-1320: a list = flat gapless rows, no dividers.
                methods.providers.forEach { provider ->
                    ProviderRow(
                        methods = methods,
                        provider = provider,
                        linking = viewModel.linkingProvider == provider.id,
                        linkEnabled = viewModel.linkingProvider == null && !viewModel.stepUp.busy,
                        onLink = {
                            viewModel.startLink(accountId, provider.id) { url ->
                                CustomTabsIntent.Builder().build().launchUrl(context, Uri.parse(url))
                            }
                        },
                        onUnlink = { unlinkTarget = provider },
                    )
                }
            }
        }
    }
    // The section's own failed actions (EXP-1637): raised HERE, so every screen
    // that shows the section shows them (Settings › Security had none).
    FailedActionToast(viewModel.failure, onShown = { viewModel.failure = null })
    // A link outcome or email change is a success toast (web parity).
    val toaster = LocalToaster.current
    LaunchedEffect(viewModel.methodsNotice) {
        viewModel.methodsNotice?.let {
            toaster.success(it)
            viewModel.methodsNotice = null
        }
    }

    val ready = (viewModel.methods as? SignInMethodsState.Ready)?.methods
    if (ready != null) {
        SettingsBand(Modifier.fillMaxWidth()) {
            // EXP-1554: the band's Add passkey action, web's (an https
            // instance only: `passkeyEnabled`).
            SectionHeader(
                "Passkeys",
                trailing = if (ready.passkeyEnabled) {
                    { SettingsFilterRow("Add passkey", "Passkeys need an https instance address.") {
                        GlassPill(
                            "Add passkey",
                            size = PillSize.Sm,
                            enabled = !viewModel.addingPasskey,
                            loading = viewModel.addingPasskey,
                            onClick = { viewModel.addPasskey(accountId, context.findActivity()) },
                            modifier = Modifier.testTag("passkey-add"),
                        )
                    } }
                } else {
                    null
                },
            )
            if (ready.passkeys.isEmpty()) {
                SettingsChrome { EmptyState(EmptyStateCopy.passkeys) }
            } else {
                ready.passkeys.forEach { passkey ->
                    PasskeyRow(
                        passkey = passkey,
                        enabled = canRemovePasskey(ready),
                        onRemove = { passkeyTarget = passkey },
                    )
                }
            }
        }
    }

    unlinkTarget?.let { target ->
        val isPassword = target.kind == "password"
        ConfirmRemoveDialog(
            prompt = if (isPassword) {
                Prompts.RemovePassword.prompt()
            } else {
                Prompts.UnlinkSignInMethod.prompt(target.name)
            },
            busy = viewModel.removing,
            onConfirm = { viewModel.unlink(accountId, target.id) { unlinkTarget = null } },
            onDismiss = { unlinkTarget = null },
        )
    }

    passkeyTarget?.let { target ->
        ConfirmRemoveDialog(
            prompt = Prompts.RemovePasskey.prompt(target.name),
            busy = viewModel.removing,
            onConfirm = { viewModel.deletePasskey(accountId, target.id) { passkeyTarget = null } },
            onDismiss = { passkeyTarget = null },
        )
    }

    viewModel.changeEmail?.let { state ->
        ChangeEmailSheet(
            state = state,
            waiting = viewModel.stepUp.busy,
            onSendCode = { viewModel.sendEmailChangeCode(accountId, it) },
            onConfirm = { viewModel.confirmEmailChange(accountId, it) },
            onBack = { viewModel.backToEmailAddress() },
            onDismiss = { viewModel.dismissChangeEmail() },
        )
    }

    // #EXP-2143 follow-up: "Confirm it's you" over the band or the Change
    // email sheet; the refused action runs again by itself once it is proved.
    StepUpHost(viewModel.stepUp)
}

@Composable
private fun EmailCodeRow(methods: SignInMethodsDto, onChange: () -> Unit) {
    MethodRow(
        glyph = {
            Icon(
                ExpIcons.uiMail,
                contentDescription = null,
                modifier = Modifier.size(18.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            )
        },
        title = "Email code",
        subtitle = emailCodeCaption(methods.email, methods.emailOtpEnabled),
        searchText = if (methods.emailOtpEnabled) "Change email" else null,
        trailing = if (methods.emailOtpEnabled) {
            { RowButton("Change", onClick = onChange, testTag = "sign-in-email-change") }
        } else {
            null
        },
    )
}

@Composable
private fun ProviderRow(
    methods: SignInMethodsDto,
    provider: SignInProviderDto,
    linking: Boolean,
    linkEnabled: Boolean,
    onLink: () -> Unit,
    onUnlink: () -> Unit,
) {
    val blocked = provider.linked && !canUnlink(methods, provider)
    val subtitle = when {
        !provider.linked -> "Not linked"
        blocked -> "Linked · your only way to sign in"
        !provider.available -> "Linked · no longer offered on this instance"
        else -> formatMethodDate(provider.linkedAt)?.let { "Linked $it" } ?: "Linked"
    }
    MethodRow(
        glyph = { ProviderGlyph(provider.kind) },
        title = provider.name,
        subtitle = subtitle,
        trailing = {
            if (provider.linked) {
                RowButton(
                    label = if (provider.kind == "password") "Remove" else "Unlink",
                    onClick = onUnlink,
                    enabled = !blocked,
                    destructive = true,
                    testTag = "sign-in-unlink-${provider.id}",
                )
            } else {
                RowButton(
                    label = if (linking) "Redirecting…" else "Link",
                    onClick = onLink,
                    enabled = linkEnabled && provider.available,
                    testTag = "sign-in-link-${provider.id}",
                )
            }
        },
    )
}

@Composable
private fun PasskeyRow(passkey: SignInPasskeyDto, enabled: Boolean, onRemove: () -> Unit) {
    val added = formatMethodDate(passkey.createdAt)?.let { "added $it" }
    // EXP-1209: the last way in reads like the web row, `added <date> · your only way to sign in`.
    val qualifier = when {
        !enabled -> "your only way to sign in"
        passkey.backedUp -> "synced across your devices"
        else -> null
    }
    val subtitle = listOfNotNull(added, qualifier).joinToString(" · ")
    MethodRow(
        glyph = {
            Icon(
                ExpIcons.authPasskey,
                contentDescription = null,
                modifier = Modifier.size(18.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            )
        },
        title = passkey.name?.takeIf { it.isNotBlank() } ?: "Passkey",
        subtitle = subtitle.ifBlank { null },
        trailing = {
            RowButton("Remove", onClick = onRemove, enabled = enabled, destructive = true)
        },
    )
}

/** Brand marks exactly as the login screen draws them; OIDC and password carry none. */
@Composable
private fun ProviderGlyph(kind: String) {
    when (kind) {
        "apple" -> Icon(
            painter = painterResource(R.drawable.ic_apple),
            contentDescription = null,
            modifier = Modifier.size(18.dp),
            tint = LocalContentColor.current,
        )
        "google" -> Icon(
            painter = painterResource(R.drawable.ic_google),
            contentDescription = null,
            modifier = Modifier.size(17.dp),
            tint = Color.Unspecified,
        )
        else -> Unit
    }
}

@Composable
private fun MethodRow(
    glyph: @Composable () -> Unit,
    title: String,
    subtitle: String?,
    trailing: (@Composable () -> Unit)?,
    /** #EXP-2549: more of the row's text a settings search knows (its button). */
    searchText: String? = null,
) {
    if (!settingsRowShown(title, listOfNotNull(subtitle, searchText).joinToString(" ").ifEmpty { null })) return
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .flatRow()
            .padding(horizontal = 12.dp, vertical = 10.dp),
    ) {
        Box(Modifier.size(24.dp), contentAlignment = Alignment.Center) { glyph() }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(
                title,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (subtitle != null) {
                Text(
                    subtitle,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (trailing != null) {
            Spacer(Modifier.width(8.dp))
            trailing()
        }
    }
}

@Composable
private fun RowButton(
    label: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    destructive: Boolean = false,
    testTag: String? = null,
) {
    OutlinedButton(
        onClick = onClick,
        enabled = enabled,
        // The web's `size="sm"` outline button beside the row text (EXP-1176:
        // the row-radius rectangle, not Material's capsule).
        shape = GlassTokens.ButtonShape,
        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 0.dp),
        modifier = Modifier
            .height(32.dp)
            .then(if (testTag != null) Modifier.testTag(testTag) else Modifier),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelMedium,
            color = when {
                !enabled -> MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Quaternary)
                destructive -> MaterialTheme.colorScheme.error
                else -> MaterialTheme.colorScheme.onSurface
            },
        )
    }
}

@Composable
private fun ConfirmRemoveDialog(
    prompt: Prompts.Prompt,
    busy: Boolean,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    // EXP-1215: the call is awaited in the card (the pill spins); a refusal
    // closes it and is a toast (FEED-79).
    // Every prompt here = Cancel + ONE destructive answer.
    val answer = prompt.actions.first { it.role != Prompts.Role.Cancel }.id
    PromptAlert(
        prompt = prompt,
        onDismiss = onDismiss,
        handlers = mapOf(answer to onConfirm),
        loading = answer.takeIf { busy },
    )
}

/** The change-email sheet (web `ChangeEmailDialog` twin): address, then the mailed code. */
@Composable
private fun ChangeEmailSheet(
    state: ChangeEmailState,
    /** The action is still on its way ("Confirm it's you" is being asked for). */
    waiting: Boolean,
    onSendCode: (String) -> Unit,
    onConfirm: (String) -> Unit,
    onBack: () -> Unit,
    onDismiss: () -> Unit,
) {
    var email by rememberSaveable { mutableStateOf(state.newEmail) }
    var code by rememberSaveable { mutableStateOf("") }
    val busy = state.sending || state.verifying || waiting
    val onCodeStep = state.step == ChangeEmailStep.Code
    GlassSheet(
        title = "Change email",
        onDismiss = onDismiss,
        primaryAction = if (onCodeStep) {
            SheetPrimaryAction(
                label = if (state.verifying) "Checking…" else "Confirm",
                onClick = { onConfirm(code) },
                enabled = code.trim().length >= 6,
                loading = state.verifying || waiting,
            )
        } else {
            SheetPrimaryAction(
                label = if (state.sending) "Sending…" else "Send code",
                onClick = { onSendCode(email) },
                enabled = email.isNotBlank(),
                loading = state.sending || waiting,
            )
        },
    ) {
        Column(
            modifier = Modifier.padding(horizontal = GlassSheetDefaults.HorizontalPadding),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                if (onCodeStep) {
                    StepUp.ChangeEmail.sent(state.newEmail)
                } else {
                    "We'll send a code to the new address. Sign-in codes, notifications and @mentions use it " +
                        "once confirmed; your old address stops working for sign-in."
                },
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (onCodeStep) {
                Text(
                    StepUp.ChangeEmail.ENDS,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                GlassTextField(
                    value = code,
                    onValueChange = { value -> code = value.filter { it.isDigit() } },
                    singleLine = true,
                    placeholder = "Code",
                    enabled = !busy,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                    modifier = Modifier.fillMaxWidth().testTag("change-email-code-field"),
                )
            } else {
                GlassTextField(
                    value = email,
                    onValueChange = { email = it },
                    singleLine = true,
                    placeholder = "you@example.com",
                    enabled = !busy,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email),
                    modifier = Modifier.fillMaxWidth().testTag("change-email-field"),
                )
            }
            // The refused address or code: invalid input, under its field.
            FieldError(state.error)
            if (onCodeStep) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.Center,
                ) {
                    TextButton(onClick = { onSendCode(state.newEmail) }, enabled = !busy) {
                        Text("Resend code")
                    }
                    TextButton(
                        onClick = {
                            code = ""
                            onBack()
                        },
                        enabled = !busy,
                    ) {
                        Text("Use a different email")
                    }
                }
            }
        }
    }
}

private val METHOD_DATE: DateTimeFormatter = DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM)

/** A wire timestamp as a short local date, or null when absent/unparseable. */
private fun formatMethodDate(value: String?): String? {
    val ms = value?.let { WireTimestamps.parseEpochMs(it) } ?: return null
    return Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).toLocalDate().format(METHOD_DATE)
}

/** P95: the Email code row's caption ×4 (web `emailCodeCaption`): the address,
 *  plus "Off on this server" when the server sends no codes. */
internal fun emailCodeCaption(email: String, enabled: Boolean): String =
    if (enabled) email else "$email · Off on this server"
