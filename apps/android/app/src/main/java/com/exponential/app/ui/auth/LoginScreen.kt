package com.exponential.app.ui.auth

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.net.Uri
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.R
import com.exponential.app.data.api.AuthWebUrls
import com.exponential.app.domain.EmailCodeSignUpCopy
import com.exponential.app.data.api.isTransportMessage
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.FieldError
import com.exponential.app.ui.components.GlassOAuthButton
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.GlassTokens

@Composable
fun LoginScreen(
    instanceUrl: String,
    onLoggedIn: () -> Unit,
    onChangeInstance: () -> Unit,
    viewModel: LoginViewModel = hiltViewModel(),
) {
    var email by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    // EXP-1026: the sign-up name the kept code resubmits with.
    var name by remember { mutableStateOf("") }
    val state by viewModel.state.collectAsStateWithLifecycle()
    val context = LocalContext.current

    // FEED-79: a request that never reached the server is a toast; the
    // server's refusal of what was typed stays inline (auth forms). The
    // config loads on open, so its failure is quiet (the Retry button); only
    // a failed Retry tap toasts.
    FailedActionToast(
        state.error?.takeIf(::isTransportFailure),
        "reach",
        "the server",
        onShown = viewModel::clearError,
    )
    var configRetried by remember { mutableStateOf(false) }
    FailedActionToast(
        state.configError?.takeIf { configRetried },
        "load",
        "the sign-in options",
        onShown = {},
        retry = viewModel::loadConfig,
    )

    // Once per success, never from the composition itself (#EXP-1597): a
    // navigation fired during composition re-fired on every recomposition.
    val loggedIn by rememberUpdatedState(onLoggedIn)
    LaunchedEffect(state.successEmail) {
        if (state.successEmail != null) loggedIn()
    }

    // The passkey path's browser handoff (EXP-857): a one-shot URL the
    // ViewModel raises when the on-device ceremony can't run. The Custom Tab
    // ends on the same exponential://oauth-return deep link MainActivity
    // already redeems.
    LaunchedEffect(state.fallbackUrl) {
        state.fallbackUrl?.let { url ->
            CustomTabsIntent.Builder().build().launchUrl(context, Uri.parse(url))
            viewModel.consumeFallbackUrl()
        }
    }

    // The cloud chooser picked a method (email / passkey): open it at once.
    LaunchedEffect(state.config) {
        if (state.config == null) return@LaunchedEffect
        when (PendingLoginMethod.consume()) {
            PendingLoginMethod.EMAIL -> viewModel.continueWithEmail()
            PendingLoginMethod.PASSKEY -> context.findActivity()?.let { viewModel.startPasskeyLogin(it) }
        }
    }

    // EXP-857 + P1/P2: the one login frame ×4 — mark, "Continue to
    // Exponential" (this screen never says "Sign in"), the instance it signs
    // into, the Continue list, Privacy · Terms.
    AuthShell(
        title = "Continue to Exponential",
        subtitle = instanceUrl.takeIf { it.isNotBlank() },
    ) {
        when {
            // EXP-1275: skeleton rows in the Continue list's geometry.
            state.configLoading -> SkeletonRows(rowHeight = 52.dp, dot = false)

            // A failed load keeps only its way forward (no toast on open).
            state.config == null -> {
                TextButton(onClick = {
                    configRetried = true
                    viewModel.loadConfig()
                }) {
                    Text("Retry")
                }
            }

            else -> {
                val config = state.config!!
                val hasOauth = config.oidcProviders.isNotEmpty() ||
                    config.googleLoginEnabled || config.appleLoginEnabled
                // "Continue with email" covers both email paths: the one-time
                // code when the instance can mail, the password form otherwise.
                val emailAvailable = config.emailOtpEnabled || config.passwordEnabled
                val codeFlow = config.emailOtpEnabled && !state.usePassword
                val busyLabel = when (state.busy) {
                    LoginBusy.SendingCode -> "Sending code…"
                    else -> "Checking…"
                }

                // Provider buttons: the shared glass OAuth button with the
                // "Continue with …" wording every client shares (EXP-577/857).
                if (config.appleLoginEnabled) {
                    GlassOAuthButton(
                        label = "Continue with Apple",
                        onClick = {
                            viewModel.appleStartUrl()?.let { url ->
                                CustomTabsIntent.Builder().build()
                                    .launchUrl(context, Uri.parse(url))
                            }
                        },
                    ) {
                        // Monochrome Apple mark, tinted with the current content
                        // color (the Compose "currentColor").
                        Icon(
                            painter = painterResource(R.drawable.ic_apple),
                            contentDescription = null,
                            modifier = Modifier.size(18.dp),
                            tint = LocalContentColor.current,
                        )
                    }
                    Spacer(Modifier.height(8.dp))
                }

                if (config.googleLoginEnabled) {
                    GlassOAuthButton(
                        label = "Continue with Google",
                        onClick = {
                            viewModel.googleStartUrl()?.let { url ->
                                CustomTabsIntent.Builder().build()
                                    .launchUrl(context, Uri.parse(url))
                            }
                        },
                    ) {
                        // Official multi-color "G" — tint must stay Unspecified so
                        // the brand colors aren't overridden.
                        Icon(
                            painter = painterResource(R.drawable.ic_google),
                            contentDescription = null,
                            modifier = Modifier.size(17.dp),
                            tint = Color.Unspecified,
                        )
                    }
                    Spacer(Modifier.height(8.dp))
                }

                config.oidcProviders.forEach { provider ->
                    GlassOAuthButton(
                        label = "Continue with ${provider.name}",
                        onClick = {
                            viewModel.oidcStartUrl(provider.id)?.let { url ->
                                CustomTabsIntent.Builder().build()
                                    .launchUrl(context, Uri.parse(url))
                            }
                        },
                    ) {}
                    Spacer(Modifier.height(8.dp))
                }

                if (emailAvailable && state.emailStep == LoginEmailStep.Hidden) {
                    GlassOAuthButton(
                        label = "Continue with email",
                        onClick = { viewModel.continueWithEmail() },
                        modifier = Modifier.testTag("login-continue-with-email"),
                    ) {
                        Icon(
                            imageVector = ExpIcons.uiMail,
                            contentDescription = null,
                            modifier = Modifier.size(18.dp),
                            tint = LocalContentColor.current,
                        )
                    }
                    Spacer(Modifier.height(8.dp))
                }

                if (emailAvailable && state.emailStep != LoginEmailStep.Hidden) {
                    if (hasOauth) {
                        Spacer(Modifier.height(8.dp))
                        HorizontalDivider()
                        Spacer(Modifier.height(16.dp))
                    }

                    if (codeFlow) {
                        if (state.emailStep == LoginEmailStep.Name) {
                            // EXP-1026: the code belongs to an address with no
                            // account yet — ask for its name, then resubmit it.
                            Text(
                                EmailCodeSignUpCopy.TITLE,
                                style = MaterialTheme.typography.titleMedium,
                                color = MaterialTheme.colorScheme.onSurface,
                            )
                            Spacer(Modifier.height(4.dp))
                            Text(
                                EmailCodeSignUpCopy.BODY,
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Spacer(Modifier.height(12.dp))
                            Text(
                                EmailCodeSignUpCopy.FIELD_LABEL,
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Spacer(Modifier.height(6.dp))
                            GlassTextField(
                                value = name,
                                onValueChange = { name = it },
                                singleLine = true,
                                placeholder = EmailCodeSignUpCopy.PLACEHOLDER,
                                keyboardOptions = KeyboardOptions(
                                    capitalization = KeyboardCapitalization.Words,
                                    imeAction = ImeAction.Done,
                                ),
                                keyboardActions = KeyboardActions(onDone = {
                                    if (!state.loading) viewModel.submitName(name)
                                }),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .testTag("login-name-field"),
                            )
                            Spacer(Modifier.height(16.dp))
                            Button(
                                onClick = { viewModel.submitName(name) },
                                enabled = !state.loading,
                                shape = GlassTokens.ButtonShape,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .testTag("login-create-account-button"),
                            ) {
                                Text(if (state.loading) busyLabel else EmailCodeSignUpCopy.BUTTON)
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.Center,
                            ) {
                                TextButton(
                                    onClick = {
                                        code = ""
                                        name = ""
                                        viewModel.changeEmail()
                                    },
                                    enabled = !state.loading,
                                    modifier = Modifier.testTag("login-change-email"),
                                ) {
                                    Text("Use a different email")
                                }
                            }
                        } else if (state.emailStep == LoginEmailStep.CodeSent) {
                            Text(
                                com.exponential.app.domain.StepUp.SignIn.sent(state.codeEmail.orEmpty()),
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Spacer(Modifier.height(12.dp))
                            GlassTextField(
                                value = code,
                                onValueChange = { code = it },
                                singleLine = true,
                                placeholder = "Code",
                                keyboardOptions = KeyboardOptions(
                                    keyboardType = KeyboardType.NumberPassword,
                                    imeAction = ImeAction.Done,
                                ),
                                keyboardActions = KeyboardActions(onDone = {
                                    if (!state.loading && code.isNotBlank()) viewModel.verifyCode(code)
                                }),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .testTag("login-code-field"),
                            )
                            Spacer(Modifier.height(16.dp))
                            Button(
                                onClick = { viewModel.verifyCode(code) },
                                enabled = !state.loading && code.isNotBlank(),
                                shape = GlassTokens.ButtonShape,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .testTag("login-submit-button"),
                            ) {
                                Text(if (state.loading) busyLabel else "Continue")
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.Center,
                            ) {
                                TextButton(
                                    onClick = { viewModel.resendCode() },
                                    enabled = !state.loading,
                                    modifier = Modifier.testTag("login-resend-code"),
                                ) {
                                    Text("Resend code")
                                }
                                TextButton(
                                    onClick = {
                                        code = ""
                                        viewModel.changeEmail()
                                    },
                                    enabled = !state.loading,
                                    modifier = Modifier.testTag("login-change-email"),
                                ) {
                                    Text("Use a different email")
                                }
                            }
                        } else {
                            GlassTextField(
                                value = email,
                                onValueChange = { email = it },
                                singleLine = true,
                                placeholder = "Email",
                                keyboardOptions = KeyboardOptions(
                                    keyboardType = KeyboardType.Email,
                                    imeAction = ImeAction.Done,
                                ),
                                keyboardActions = KeyboardActions(onDone = {
                                    if (!state.loading && email.isNotBlank()) viewModel.sendCode(email.trim())
                                }),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .testTag("login-email-field"),
                            )
                            Spacer(Modifier.height(16.dp))
                            Button(
                                onClick = { viewModel.sendCode(email.trim()) },
                                enabled = !state.loading && email.isNotBlank(),
                                shape = GlassTokens.ButtonShape,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .testTag("login-submit-button"),
                            ) {
                                Text(if (state.loading) busyLabel else "Send code")
                            }
                            // An instance with both paths on keeps the password
                            // form one tap away; the code flow is primary.
                            if (config.passwordEnabled) {
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.Center,
                                ) {
                                    TextButton(
                                        onClick = { viewModel.usePasswordInstead() },
                                        modifier = Modifier.testTag("login-use-password"),
                                    ) {
                                        Text("Use a password instead")
                                    }
                                }
                            }
                        }
                    } else {
                        GlassTextField(
                            value = email,
                            onValueChange = { email = it },
                            singleLine = true,
                            placeholder = "Email",
                            keyboardOptions = KeyboardOptions(
                                keyboardType = KeyboardType.Email,
                                imeAction = ImeAction.Next,
                            ),
                            modifier = Modifier
                                .fillMaxWidth()
                                .testTag("login-email-field"),
                        )
                        Spacer(Modifier.height(12.dp))
                        GlassTextField(
                            value = password,
                            onValueChange = { password = it },
                            singleLine = true,
                            placeholder = "Password",
                            visualTransformation = PasswordVisualTransformation(),
                            keyboardOptions = KeyboardOptions(
                                keyboardType = KeyboardType.Password,
                                imeAction = ImeAction.Done,
                            ),
                            keyboardActions = KeyboardActions(onDone = {
                                if (!state.loading && email.isNotBlank() && password.isNotBlank()) viewModel.signIn(email = email, password = password)
                            }),
                            modifier = Modifier
                                .fillMaxWidth()
                                .testTag("login-password-field"),
                        )
                        Spacer(Modifier.height(16.dp))
                        Button(
                            onClick = { viewModel.signIn(email = email, password = password) },
                            enabled = !state.loading && email.isNotBlank() && password.isNotBlank(),
                            shape = GlassTokens.ButtonShape,
                            modifier = Modifier
                                .fillMaxWidth()
                                .testTag("login-submit-button"),
                        ) {
                            Text(if (state.loading) busyLabel else "Continue")
                        }

                        // Sign-up and password reset are web flows on every native
                        // client (desktop parity) — hand off to a Custom Tab, and
                        // only for what the server publishes as available.
                        if (config.passwordResetEnabled || config.signupEnabled) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.Center,
                            ) {
                                if (config.passwordResetEnabled) {
                                    TextButton(
                                        onClick = {
                                            CustomTabsIntent.Builder().build().launchUrl(
                                                context,
                                                Uri.parse(AuthWebUrls.forgotPassword(instanceUrl)),
                                            )
                                        },
                                        modifier = Modifier.testTag("login-forgot-password-link"),
                                    ) {
                                        Text("Forgot password?")
                                    }
                                }
                                if (config.signupEnabled) {
                                    TextButton(
                                        onClick = {
                                            CustomTabsIntent.Builder().build().launchUrl(
                                                context,
                                                Uri.parse(AuthWebUrls.register(instanceUrl)),
                                            )
                                        },
                                        modifier = Modifier.testTag("login-create-account-link"),
                                    ) {
                                        Text("Create account")
                                    }
                                }
                            }
                        }
                    }

                    Spacer(Modifier.height(8.dp))
                }

                if (config.passkeyEnabled) {
                    GlassOAuthButton(
                        label = "Login with passkey",
                        onClick = {
                            context.findActivity()?.let { viewModel.startPasskeyLogin(it) }
                        },
                        modifier = Modifier.testTag("login-passkey-button"),
                    ) {
                        Icon(
                            imageVector = ExpIcons.authPasskey,
                            contentDescription = null,
                            modifier = Modifier.size(18.dp),
                            tint = LocalContentColor.current,
                        )
                    }
                    Spacer(Modifier.height(8.dp))
                }

                // The server refused what was typed: invalid input, inline.
                val refusal = state.error?.takeUnless(::isTransportFailure)
                if (refusal != null) {
                    Spacer(Modifier.height(12.dp))
                    FieldError(refusal)
                }
            }
        }

        Spacer(Modifier.height(16.dp))

        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center) {
            TextButton(onClick = onChangeInstance) {
                Text("Connect to a different instance")
            }
        }
    }
}

// CredentialManager needs the hosting Activity (it shows a system sheet), and
// LocalContext hands back a wrapper inside a ComponentActivity.
internal fun Context.findActivity(): Activity? {
    var ctx: Context = this
    while (ctx is ContextWrapper) {
        if (ctx is Activity) return ctx
        ctx = ctx.baseContext
    }
    return null
}

/** [com.exponential.app.data.api.AuthApi]'s answer when a call never reached the server. */
private fun isTransportFailure(message: String): Boolean =
    isTransportMessage(message) || message == "Network error"
