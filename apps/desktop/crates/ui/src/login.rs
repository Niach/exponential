//! The auth screen (masterplan-v3 §4.2 "Auth" / §5.7 — pixel parity
//! with `apps/web/src/routes/auth/login.tsx` + `auth-form-shell.tsx` +
//! `oauth-provider-buttons.tsx` at compact density).
//!
//! Layout, top to bottom, mirroring the web card with the native
//! instance-picker addition (§4.2):
//!
//! - the **brand head** (web `BrandHeading`, EXP-1176): the 56px mark over
//!   the title "Continue to Exponential", no wordmark, no blurb, no card —
//!   the form sits on the bare page gradient,
//! - the **native instance picker the web does not need** — the
//! **Exponential Cloud choice comes FIRST** (the Linux login was
//!   missing the leading cloud button), then Self-hosted with a base-URL
//!   `Input`,
//! - EXP-857: ONE list of `Continue with …` methods, in the contract's order
//!   and with its byte-identical labels (shared by all four clients): Apple,
//!   Google, each configured OIDC provider, "Continue with email", "Login
//!   with passkey" — each `outline` full-width, gated on
//!   `GET /api/auth-config` of the chosen instance. No button on this screen
//!   says "Sign in" any more, and there is no "or" divider: the email step is
//!   revealed IN PLACE by "Continue with email", never shown up front.
//! - the revealed email step is either the one-time-code flow (email → "Send
//!   code" → "We sent a code to …" + code + "Continue", with "Resend
//!   code" / "Use a different email") when the instance mails codes, or the
//!   email/password form (the password `Input` keeps the web `PasswordInput`
//!   show/hide **eye toggle**) with the web footer **"Don't have an account?
//!   Register"** link (opens the instance's `/auth/login` in the browser).
//!   With both enabled the code flow is primary and "Use a password instead"
//!   switches over.
//! - "Login with passkey" has no native ceremony on the desktop: it opens the
//!   EXP-857 browser handoff (`provider=browser`), which ends on the very
//!   same `exponential://oauth-return` deep link as the social providers.
//!
//! OAuth opens the system browser through the `api::opener` chain (§5.7 —
//! never a raw `xdg-open`); when the ENTIRE chain fails the URL surfaces in
//! a **copyable row** (degrade to copy-paste, never a dead end). The
//! callback lands via `on_open_urls` → [`crate::oauth::handle_open_urls`].
//!
//! The shell renders this view whenever the session machine is not
//! `Synced` — including `AuthExpired`, the dead-token routing
//! (never an empty board).

use std::sync::atomic::{AtomicUsize, Ordering};

use gpui::{
    div, App, AppContext as _, ClipboardItem, Entity, FontWeight, Global, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};
use sync::{SessionPhase, Store};

use crate::controls::{glass_input, WebControl as _};
use crate::icons::{registry, ExpIcon};
use crate::session::{connect_account, AuthContext};

/// The cloud instance the "Exponential Cloud" button targets (§4.2). Channel-
/// selected at compile time (mirrors iOS `AppConstants.defaultCloudUrl`):
/// production builds point at `app.exponential.at`, staging builds
/// (`--features staging`) at `next.exponential.at`.
#[cfg(not(feature = "staging"))]
const CLOUD_INSTANCE: &str = "https://app.exponential.at";
#[cfg(feature = "staging")]
const CLOUD_INSTANCE: &str = "https://next.exponential.at";

/// The effective cloud instance. The compile-time channel is the default, but
/// `EXP_INSTANCE_URL` overrides it at runtime so the `dev:desktop*` scripts can
/// retarget local/staging/prod without a recompile (e.g.
/// `EXP_INSTANCE_URL=http://localhost:3000`).
pub(crate) fn cloud_instance() -> String {
    match std::env::var("EXP_INSTANCE_URL") {
        Ok(url) if !url.trim().is_empty() => api::login::normalize_instance_url(&url),
        _ => CLOUD_INSTANCE.to_string(),
    }
}

/// Which instance the user is signing in to (cloud FIRST).
#[derive(Clone, Copy, PartialEq, Eq)]
enum InstanceChoice {
    Cloud,
    SelfHosted,
}

/// DEV-ONLY `EXP_DEV_LOGIN` values: `cloud` | `self-hosted` (anything else =
/// the prefill-derived default). The self-hosted card — the "Server URL"
/// input — is otherwise only reachable by clicking the toggle link.
fn parse_dev_login(spec: &str) -> Option<InstanceChoice> {
    match spec {
        "cloud" => Some(InstanceChoice::Cloud),
        "self-hosted" => Some(InstanceChoice::SelfHosted),
        _ => None,
    }
}

/// EXP-857 contract copy: the method-button labels, byte-identical on all
/// four clients. No button on this screen may say "Sign in" any more (the
/// lock test below).
const LABEL_CONTINUE_APPLE: &str = "Continue with Apple";
const LABEL_CONTINUE_GOOGLE: &str = "Continue with Google";
const LABEL_CONTINUE_EMAIL: &str = "Continue with email";
const LABEL_LOGIN_PASSKEY: &str = "Login with passkey";
/// The browser handoff is running — the label every provider button shares
/// while its attempt is open.
const LABEL_WAITING_BROWSER: &str = "Waiting for your browser…";

/// EXP-1026: the name step of an email-code sign-up — byte-identical ×4
/// (web `lib/auth/sign-up-copy.ts` `SIGN_UP_NAME_COPY`, locked below).
const NAME_STEP_TITLE: &str = "What should we call you?";
const NAME_STEP_BODY: &str = "This is how your teammates see you.";
const NAME_STEP_LABEL: &str = "Name";
const NAME_STEP_PLACEHOLDER: &str = "Your name";
const NAME_STEP_BUTTON: &str = "Create account";
const NAME_STEP_EMPTY_ERROR: &str = "Enter your name to continue.";

/// "Continue with <OIDC provider name>" (one button per configured provider).
fn oidc_label(provider_name: &str) -> String {
    format!("Continue with {provider_name}")
}

/// Which step "Continue with email" reveals: the one-time-code flow when the
/// instance mails codes, else the classic password form.
fn revealed_email_step(email_otp_enabled: bool) -> EmailStep {
    if email_otp_enabled {
        EmailStep::Address
    } else {
        EmailStep::Password
    }
}

/// EXP-857: how far the email method has been revealed. The screen opens on
/// [`EmailStep::Hidden`] (method buttons only) — "Continue with email" swaps
/// that button for the step below, in place.
#[derive(Clone, Debug, PartialEq, Eq)]
enum EmailStep {
    /// Not revealed — the "Continue with email" button is showing.
    Hidden,
    /// One-time-code flow, step 1: the address + "Send code".
    Address,
    /// One-time-code flow, step 2: the code for `sent_to`.
    Code { sent_to: SharedString },
    /// EXP-1026 step 3, only for a NEW address: the server answered
    /// `NAME_REQUIRED` (code left intact) — ask the name, then resubmit the
    /// SAME code with it.
    Name { sent_to: SharedString },
    /// The classic email + password form (the only step on an instance
    /// without mail, and reachable from [`EmailStep::Address`] when both
    /// methods are on).
    Password,
}

pub struct LoginView {
    choice: InstanceChoice,
    server: Entity<InputState>,
    email: Entity<InputState>,
    password: Entity<InputState>,
    /// The mailed one-time code (EXP-857).
    code: Entity<InputState>,
    /// EXP-1026: the new account's name (the name step).
    name: Entity<InputState>,
    /// Which part of the email method is on screen.
    email_step: EmailStep,
    /// `send_sign_in_code` in flight ("Sending code…"). Local, not a session
    /// phase: mailing a code is not a sign-in attempt.
    sending_code: bool,
    /// `GET /api/auth-config` of `config_for` (§5.7 step 1 — gates which
    /// methods render). `None` until the first fetch lands.
    auth_config: Option<api::AuthConfig>,
    config_for: Option<String>,
    /// A fetch for `config_for` is in flight. While pending (and nothing
    /// fetched yet) the card shows a spinner instead of guessing at the
    /// method list — the old password-form default flashed a WRONG screen on
    /// every cloud first start, where password auth is off (EXP-418). Once
    /// the fetch settles, a failure still falls back to the password form
    /// (iOS-parity tolerance) — just never *before* the answer.
    config_pending: bool,
    /// OAuth attempt in flight (browser opened; label parity with web's
    /// "Redirecting…"). Buttons stay enabled so an abandoned browser tab
    /// never wedges the login.
    pending_provider: Option<String>,
    /// Opener degradation: the OAuth URL to copy when the opener chain failed.
    copy_url: Option<SharedString>,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl LoginView {
    pub fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        // Prefill from the last remembered account (login after sign-out /
        // session expiry should not retype the instance + email).
        let remembered = cx
            .try_global::<AuthContext>()
            .and_then(|auth| auth.auth.accounts().into_iter().next_back());
        let (server_prefill, email_prefill) = remembered
            .map(|account| (account.instance_url, account.email))
            .unwrap_or_else(|| (String::new(), String::new()));
        let cloud = cloud_instance();
        // DEV-ONLY (§11.4 headless verification, same family as
        // EXP_DEV_SCREEN/EXP_DEV_TOOL): pin which instance card the login
        // opens on so a capture run can photograph the self-hosted state
        // without synthetic input. Unset/unknown = the prefill-derived
        // default below. Never document for users.
        let choice = std::env::var("EXP_DEV_LOGIN")
            .ok()
            .as_deref()
            .map(str::trim)
            .and_then(parse_dev_login)
            .unwrap_or_else(|| {
                if server_prefill.is_empty() || server_prefill == cloud {
                    InstanceChoice::Cloud
                } else {
                    InstanceChoice::SelfHosted
                }
            });

        let server = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://exponential.example.com")
                .default_value(if server_prefill == cloud {
                    String::new()
                } else {
                    server_prefill
                })
        });
        let email = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("you@example.com")
                .default_value(email_prefill)
        });
        let password =
            cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true));
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("123456"));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(NAME_STEP_PLACEHOLDER));

        let mut subscriptions = Vec::new();
        // Enter in email/password/code submits the step that is showing (web
        // form submit).
        for input in [&email, &password, &code, &name] {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.submit(window, cx);
                    }
                },
            ));
        }
        // Self-hosted URL commit (Enter or blur) refreshes the auth-config.
        subscriptions.push(cx.subscribe_in(
            &server,
            window,
            |this, _, event: &InputEvent, _window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.fetch_auth_config(cx);
                }
                _ => {}
            },
        ));
        // Re-render on session-phase changes (SigningIn busy state,
        // AuthExpired banner, OAuth completion).
        let state = Store::global(cx).state();
        subscriptions.push(cx.observe(&state, |_, _, cx| cx.notify()));
        // The OAuth browser round-trip completes on the App (crate::oauth),
        // with no view in hand — adopt its failures here so a failed callback
        // can never snap back to a silent, stale-looking form.
        subscriptions.push(cx.observe_global::<OAuthFailure>(|this, cx| {
            let Some(message) = cx
                .try_global::<OAuthFailure>()
                .and_then(|failure| failure.message.clone())
            else {
                return;
            };
            // The attempt is over — drop the "Waiting for your browser…" label.
            // FEED-79: a failed browser sign-in is the error toast.
            this.pending_provider = None;
            crate::action_error::failed_action("sign", "you in", Some(message.to_string()), cx);
            cx.notify();
        }));

        let mut this = Self {
            choice,
            server,
            email,
            password,
            code,
            name,
            email_step: EmailStep::Hidden,
            sending_code: false,
            auth_config: None,
            config_for: None,
            config_pending: false,
            pending_provider: None,
            copy_url: None,
            // What "Reset IDE data" left on the server.
            error: cx.try_global::<AuthContext>().and_then(|auth| crate::reset::take_note(&auth.data_dir)).map(Into::into),
            _subscriptions: subscriptions,
        };
        this.fetch_auth_config(cx);
        this
    }

    /// The instance URL sign-in targets right now. `None` = self-hosted with
    /// an empty URL field.
    fn effective_instance(&self, cx: &App) -> Option<String> {
        match self.choice {
            InstanceChoice::Cloud => Some(cloud_instance()),
            InstanceChoice::SelfHosted => {
                let raw = self.server.read(cx).value().trim().to_string();
                (!raw.is_empty()).then(|| api::login::normalize_instance_url(&raw))
            }
        }
    }

    fn set_choice(&mut self, choice: InstanceChoice, cx: &mut gpui::Context<Self>) {
        if self.choice == choice {
            return;
        }
        self.choice = choice;
        self.copy_url = None;
        self.fetch_auth_config(cx);
        cx.notify();
    }

    /// §5.7 step 1: `GET /api/auth-config` for the chosen instance (stale
    /// responses are dropped by comparing the fetched-for URL).
    ///
    /// EXP-633: every in-flight fetch holds a [`ConfigPendingGuard`], so the
    /// capture pipeline's ready probe can wait for the real provider buttons
    /// instead of photographing the placeholder spinner.
    fn fetch_auth_config(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(instance) = self.effective_instance(cx) else {
            self.auth_config = None;
            self.config_for = None;
            self.config_pending = false;
            return;
        };
        if self.config_for.as_deref() == Some(instance.as_str()) {
            return; // already have (or are fetching) this instance's config
        }
        self.config_for = Some(instance.clone());
        self.auth_config = None;
        self.config_pending = true;
        // A different instance offers different methods — never leave a
        // revealed step (or a mailed code) from the previous one on screen.
        self.email_step = EmailStep::Hidden;
        self.sending_code = false;

        let auth = cx.global::<AuthContext>().clone();
        let pending = ConfigPendingGuard::new();
        cx.spawn(async move |this, cx| {
            // Dropped when the fetch lands OR when the task itself is dropped
            // (window closed mid-flight) — the counter can never leak.
            let _pending = pending;
            let client = auth.client.clone();
            let fetch_for = instance.clone();
            let result = cx
                .background_executor()
                .spawn(async move { client.fetch_auth_config(&fetch_for) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.config_for.as_deref() != Some(instance.as_str()) {
                    return; // instance changed while in flight
                }
                this.config_pending = false;
                match result {
                    Ok(config) => this.auth_config = Some(config),
                    Err(err) => {
                        // Tolerant: the form stays usable on its defaults.
                        log::warn!("[ui] auth-config fetch failed for {instance}: {err}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -- OAuth (§5.7) -------------------------------------------------

    // Each attempt mints a PKCE pair (REV-13): the S256 challenge rides the
    // start URL, the verifier is held by crate::oauth::PendingOAuth (memory
    // only, last-start-wins) for the code exchange on the callback.

    fn sign_in_with_google(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(instance) = self.effective_instance(cx) else {
            self.error = Some("Enter your server URL first.".into());
            cx.notify();
            return;
        };
        let pkce = api::login::generate_pkce();
        let url = api::login::google_oauth_start_url(&instance, &pkce.challenge);
        self.launch_oauth("google", instance, url, pkce.verifier, cx);
    }

    fn sign_in_with_apple(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(instance) = self.effective_instance(cx) else {
            self.error = Some("Enter your server URL first.".into());
            cx.notify();
            return;
        };
        let pkce = api::login::generate_pkce();
        let url = api::login::apple_oauth_start_url(&instance, &pkce.challenge);
        self.launch_oauth("apple", instance, url, pkce.verifier, cx);
    }

    fn sign_in_with_oidc(&mut self, provider_id: String, cx: &mut gpui::Context<Self>) {
        let Some(instance) = self.effective_instance(cx) else {
            self.error = Some("Enter your server URL first.".into());
            cx.notify();
            return;
        };
        let pkce = api::login::generate_pkce();
        let url = api::login::oidc_oauth_start_url(&instance, &provider_id, &pkce.challenge);
        self.launch_oauth(&provider_id, instance, url, pkce.verifier, cx);
    }

    /// EXP-857 "Login with passkey". The desktop runs no native WebAuthn
    /// ceremony: it opens the browser handoff (`provider=browser`), where the
    /// user authenticates with their passkey (or anything else) and the web
    /// page ends on the SAME `exponential://oauth-return` deep link every
    /// social provider uses — so the existing PKCE + exchange path completes
    /// the sign-in unchanged.
    fn sign_in_with_passkey(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(instance) = self.effective_instance(cx) else {
            self.error = Some("Enter your server URL first.".into());
            cx.notify();
            return;
        };
        let pkce = api::login::generate_pkce();
        let url = api::login::browser_login_start_url(&instance, &pkce.challenge);
        self.launch_oauth("passkey", instance, url, pkce.verifier, cx);
    }

    fn launch_oauth(
        &mut self,
        provider: &str,
        instance: String,
        url: String,
        verifier: String,
        cx: &mut gpui::Context<Self>,
    ) {
        self.error = None;
        self.copy_url = None;
        self.pending_provider = Some(provider.to_string());
        match crate::oauth::start(instance, url, verifier, cx) {
            Ok(()) => {}
            Err(url) => {
                // The whole opener chain failed — degrade to a
                // copyable URL, never a dead end. The pending attempt (incl.
                // the PKCE verifier) is already recorded, so the copied link
                // still completes in this process.
                self.pending_provider = None;
                self.copy_url = Some(url.into());
                self.error =
                    Some("Couldn't open your browser. Open this link manually:".into());
            }
        }
        cx.notify();
    }

    /// Web footer "Register" link — the desktop opens the instance's
    /// `/auth/login` (sign-up lives there) in the system browser (registration is a web flow).
    /// EXP-759: `ref=desktop-app` rides along so the web signup records this
    /// app as the signup source (`users.signup_ref`).
    fn open_register(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(instance) = self.effective_instance(cx) else {
            self.error = Some("Enter your server URL first.".into());
            cx.notify();
            return;
        };
        let url = format!(
            "{}/auth/login?ref=desktop-app",
            instance.trim_end_matches('/')
        );
        cx.background_executor()
            .spawn(async move {
                if let Err(err) = api::opener::open_in_browser(&url) {
                    log::warn!("[ui] register: browser open failed: {err}");
                }
            })
            .detach();
    }

    // -- Email step (EXP-857) / password (§5.7 step 3) --------------------------

    /// "Continue with email": reveal the step in place — the one-time-code
    /// flow when the instance mails codes, else the password form.
    fn reveal_email(&mut self, cx: &mut gpui::Context<Self>) {
        self.error = None;
        self.copy_url = None;
        self.email_step = revealed_email_step(self.email_otp_enabled());
        cx.notify();
    }

    fn email_otp_enabled(&self) -> bool {
        self.auth_config
            .as_ref()
            .is_some_and(|config| config.email_otp_enabled)
    }

    /// "Use a password instead" (both methods on) / "Use a different email"
    /// (back to step 1 of the code flow).
    fn set_email_step(&mut self, step: EmailStep, cx: &mut gpui::Context<Self>) {
        self.error = None;
        self.email_step = step;
        cx.notify();
    }

    /// "Send code" / "Resend code": mail a one-time code and move to
    /// the code step. The server answers 200 even for an unknown address, so
    /// success here never reveals whether the account exists.
    fn send_code(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.sending_code {
            return;
        }
        let Some(server) = self.effective_instance(cx) else {
            self.error = Some("Enter your server URL first.".into());
            cx.notify();
            return;
        };
        let email = self.email.read(cx).value().trim().to_string();
        if email.is_empty() {
            self.error = Some("Enter your email address.".into());
            cx.notify();
            return;
        }

        self.error = None;
        self.copy_url = None;
        crate::reset::somebody_comes();
        self.sending_code = true;
        cx.notify();

        let auth = cx.global::<AuthContext>().clone();
        cx.spawn_in(window, async move |this, cx| {
            // Blocking HTTP on a background thread (§3.5 — never on the
            // foreground executor).
            let client = auth.client.clone();
            let (server_bg, email_bg) = (server.clone(), email.clone());
            let result = cx
                .background_executor()
                .spawn(async move { client.send_sign_in_code(&server_bg, &email_bg) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending_code = false;
                match result {
                    Ok(api::login::CodeSend::Sent) => {
                        // A fresh code invalidates whatever is in the field.
                        this.code
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        this.email_step = EmailStep::Code {
                            sent_to: email.clone().into(),
                        };
                    }
                    // No new code went out, but the last one still works:
                    // say so and go on to the code field.
                    Ok(api::login::CodeSend::TooMany(message)) => {
                        this.email_step = EmailStep::Code {
                            sent_to: email.clone().into(),
                        };
                        this.error = Some(message.into());
                    }
                    // FEED-79: a request that never reached the server is a
                    // toast; the server's refusal (the address) stays under
                    // the field.
                    Err(err @ api::ApiError::Transport { .. }) => {
                        crate::action_error::failed_action_err("send", "the code", &err, cx)
                    }
                    Err(err) => this.error = Some(err.user_message().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Enter / the step's primary button: whichever submit the visible step
    /// means.
    fn submit(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        match self.email_step.clone() {
            EmailStep::Hidden => {}
            EmailStep::Address => self.send_code(window, cx),
            EmailStep::Code { sent_to } => self.submit_code(&sent_to, None, cx),
            EmailStep::Name { sent_to } => {
                let name = self.name.read(cx).value().trim().to_string();
                if name.is_empty() {
                    self.error = Some(NAME_STEP_EMPTY_ERROR.into());
                    cx.notify();
                    return;
                }
                self.submit_code(&sent_to, Some(name), cx)
            }
            EmailStep::Password => self.submit_password(cx),
        }
    }

    /// Redeem the mailed code (`POST /api/auth/sign-in/email-otp`). `name`
    /// rides only the EXP-1026 name step's resubmit.
    fn submit_code(&mut self, sent_to: &str, name: Option<String>, cx: &mut gpui::Context<Self>) {
        if Store::global(cx).session(cx) == SessionPhase::SigningIn {
            return;
        }
        let Some(server) = self.effective_instance(cx) else {
            self.error = Some("Enter your server URL first.".into());
            cx.notify();
            return;
        };
        let code = self.code.read(cx).value().trim().to_string();
        if code.is_empty() {
            self.error = Some("Enter the code from your email.".into());
            cx.notify();
            return;
        }

        let client = cx.global::<AuthContext>().client.clone();
        let (request_server, email) = (server.clone(), sent_to.to_string());
        self.run_sign_in(
            server,
            move || {
                client.sign_in_with_email_code(&request_server, &email, &code, name.as_deref())
            },
            // The OTP codes already carry the contract's copy (api's
            // `otp_error_message`), so the server message wins here.
            |err| err.user_message(),
            cx,
        );
    }

    fn submit_password(&mut self, cx: &mut gpui::Context<Self>) {
        if Store::global(cx).session(cx) == SessionPhase::SigningIn {
            return;
        }
        let Some(server) = self.effective_instance(cx) else {
            self.error = Some("Enter your server URL first.".into());
            cx.notify();
            return;
        };
        let email = self.email.read(cx).value().trim().to_string();
        let password = self.password.read(cx).value().to_string();
        if email.is_empty() || password.is_empty() {
            self.error = Some("Email and password are required.".into());
            cx.notify();
            return;
        }

        let client = cx.global::<AuthContext>().client.clone();
        let request_server = server.clone();
        self.run_sign_in(
            server,
            move || client.sign_in_with_password(&request_server, &email, &password),
            sign_in_error_message,
            cx,
        );
    }

    /// The shared tail of every credential sign-in (password or one-time
    /// code): run `request` on the background executor, then adopt the
    /// session.
    fn run_sign_in(
        &mut self,
        server: String,
        request: impl FnOnce() -> Result<api::SignInSuccess, api::ApiError> + Send + 'static,
        error_message: fn(&api::ApiError) -> String,
        cx: &mut gpui::Context<Self>,
    ) {
        self.error = None;
        self.copy_url = None;
        crate::reset::somebody_comes();
        Store::global(cx).clone().begin_sign_in(cx);
        cx.notify();

        let auth = cx.global::<AuthContext>().clone();
        // App-level task (NOT spawn_in): the session transition must complete
        // even if the initiating window/view is closed mid-flight — a
        // view-bound update would silently drop the result and wedge the §5
        // state machine in `SigningIn` forever (every window's login surface
        // renders disabled). The error message is a best-effort view update.
        cx.spawn(async move |this, cx| {
            // Blocking HTTP on a background thread (§3.5 — never on the
            // foreground executor).
            let result = cx
                .background_executor()
                .spawn(async move { request() })
                .await;

            // EXP-1026: a new address without a name pauses on the name step
            // (the code is still good) instead of reading as an error.
            let mut name_required = false;
            let error: Option<String> = cx.update(|cx| {
                let store = Store::global(cx).clone();
                match result {
                    Ok(success) => {
                        match auth.auth.sign_in(&server, &success.token, &success.user) {
                            Ok(account) => {
                                if connect_account(&account, cx) {
                                    None
                                } else {
                                    Some(
                                        "Signed in, but the local sync store failed to open."
                                            .to_string(),
                                    )
                                }
                            }
                            Err(err) => {
                                store.abort_sign_in(cx);
                                Some(format!("Could not store the session: {err}"))
                            }
                        }
                    }
                    Err(err) => {
                        store.abort_sign_in(cx);
                        if api::login::is_name_required(&err) {
                            name_required = true;
                            None
                        } else if matches!(err, api::ApiError::Transport { .. }) {
                            // FEED-79: never reached the server — a toast;
                            // what was typed is fine.
                            crate::action_error::failed_action_err("sign", "you in", &err, cx);
                            None
                        } else {
                            Some(error_message(&err))
                        }
                    }
                }
            });

            if name_required {
                let _ = this.update(cx, |this, cx| {
                    if let EmailStep::Code { sent_to } = this.email_step.clone() {
                        this.error = None;
                        this.email_step = EmailStep::Name { sent_to };
                        cx.notify();
                    }
                });
            }
            if let Some(message) = error {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some(message.into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // -- render pieces ----------------------------------------------------------

    /// The Server URL field, shown only in self-hosted mode (§4.2). Cloud is
    /// the primary path, so it needs no picker chrome — the OAuth/password
    /// methods for `app.exponential.at` render directly. Self-hosting is a
    /// small text link (see [`Self::render_instance_toggle`]).
    fn render_server_input(
        &self,
        window: &Window,
        cx: &mut gpui::Context<Self>,
    ) -> Option<impl IntoElement> {
        if self.choice != InstanceChoice::SelfHosted {
            return None;
        }
        Some(labeled(cx, "Server URL", glass_input(&self.server, window, cx).web_input()))
    }

    /// The small, muted instance toggle: most users are on the cloud, so
    /// self-hosting is demoted to a subtle text link below the sign-in methods
    /// (EXP-14) — "Use a self-hosted instance" in cloud mode, and the reverse
    /// once the self-hosted URL field is showing.
    fn render_instance_toggle(&self, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let cloud = self.choice == InstanceChoice::Cloud;
        let (label, next) = if cloud {
            ("Use a self-hosted instance", InstanceChoice::SelfHosted)
        } else {
            ("Use Exponential Cloud", InstanceChoice::Cloud)
        };
        h_flex().justify_center().child(
            div()
                .id("login-instance-toggle")
                .role(gpui::Role::Button)
                .aria_label(label)
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .cursor_pointer()
                .hover(|style| style.text_decoration_1())
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_choice(next, cx);
                })),
        )
    }

    /// EXP-857: the ONE method list, in the contract's order with its
    /// byte-identical labels — Apple, Google, each OIDC provider, "Continue
    /// with email", "Login with passkey" — each outline full-width. The email
    /// button is REPLACED in place by the revealed email step, so the screen
    /// never shows a form the user did not ask for (and there is no "or"
    /// divider any more).
    fn render_methods(
        &self,
        config: &api::AuthConfig,
        signing_in: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Option<impl IntoElement> {
        let email_method = config.email_otp_enabled || config.password_enabled;
        if config.oidc_providers.is_empty()
            && !config.google_login_enabled
            && !config.apple_login_enabled
            && !config.passkey_enabled
            && !email_method
        {
            return None;
        }

        // EXP-1176: 10px between the methods (web `space-y-2.5`).
        let mut section = v_flex().gap_2p5();
        if config.apple_login_enabled {
            let pending = self.pending_provider.as_deref() == Some("apple");
            section = section.child(
                Button::new("login-apple")
                    .outline().web_md()
                    .w_full()
                    // Apple's mark is monochrome by design — the standard
                    // tinted-Icon pipeline is exactly right (EXP-9).
                    .icon(Icon::from(ExpIcon::Apple))
                    .label(if pending {
                        LABEL_WAITING_BROWSER
                    } else {
                        LABEL_CONTINUE_APPLE
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.sign_in_with_apple(cx))),
            );
        }
        if config.google_login_enabled {
            let pending = self.pending_provider.as_deref() == Some("google");
            let google_label = if pending { LABEL_WAITING_BROWSER } else { LABEL_CONTINUE_GOOGLE };
            section = section.child(
                Button::new("login-google")
                    .accessibility_label(google_label)
                    .outline().web_md()
                    .w_full()
                    // The official multi-color "G" (EXP-9). `Button::icon`/
                    // gpui's `svg()` is an alpha-mask tinted with ONE color,
                    // so the brand mark goes through gpui's full-color `img()`
                    // path instead (same embedded-asset registry) as button
                    // children — mirroring the icon+label markup Button emits.
                    .child(gpui::img("icons/google.svg").size_4().flex_none())
                    .child(
                        div()
                            .flex_none()
                            .line_height(gpui::relative(1.))
                            .child(google_label),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.sign_in_with_google(cx))),
            );
        }
        for provider in &config.oidc_providers {
            let pending = self.pending_provider.as_deref() == Some(provider.id.as_str());
            let label = if pending {
                LABEL_WAITING_BROWSER.to_string()
            } else {
                oidc_label(&provider.name)
            };
            let provider_id = provider.id.clone();
            section = section.child(
                Button::new(SharedString::from(format!("login-oidc-{}", provider.id)))
                    .outline().web_md()
                    .w_full()
                    .label(SharedString::from(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sign_in_with_oidc(provider_id.clone(), cx);
                    })),
            );
        }
        if email_method {
            section = section.child(if self.email_step == EmailStep::Hidden {
                div().child(
                    Button::new("login-email")
                        .outline().web_md()
                        .w_full()
                        .icon(Icon::from(registry::UI_MAIL))
                        .label(LABEL_CONTINUE_EMAIL)
                        .on_click(cx.listener(|this, _, _, cx| this.reveal_email(cx))),
                )
            } else {
                div().child(self.render_email_step(config, signing_in, window, cx))
            });
        }
        if config.passkey_enabled {
            let pending = self.pending_provider.as_deref() == Some("passkey");
            section = section.child(
                Button::new("login-passkey")
                    .outline().web_md()
                    .w_full()
                    .icon(Icon::from(registry::AUTH_PASSKEY))
                    .label(if pending {
                        LABEL_WAITING_BROWSER
                    } else {
                        LABEL_LOGIN_PASSKEY
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.sign_in_with_passkey(cx))),
            );
        }
        Some(section)
    }

    /// The revealed email step (EXP-857): the one-time-code flow when the
    /// instance mails codes, else the classic password form.
    fn render_email_step(
        &self,
        config: &api::AuthConfig,
        signing_in: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let mut step = v_flex().gap_3();
        match &self.email_step {
            // Never rendered (the button shows instead) — kept total.
            EmailStep::Hidden => {}
            EmailStep::Address => {
                step = step
                    .child(labeled(
                        cx,
                        "Email",
                        glass_input(&self.email, window, cx).web_input(),
                    ))
                    .child(
                        Button::new("login-send-code")
                            .primary().web_md()
                            .w_full()
                            .label(if self.sending_code {
                                "Sending code…"
                            } else {
                                "Send code"
                            })
                            .loading(self.sending_code)
                            .disabled(self.sending_code)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.send_code(window, cx)
                            })),
                    );
                if config.password_enabled {
                    // Both methods on: the code flow is primary, the password
                    // form one text link away.
                    step = step.child(Self::text_link(
                        "login-use-password",
                        "Use a password instead",
                        cx,
                        |this, _window, cx| this.set_email_step(EmailStep::Password, cx),
                    ));
                }
            }
            EmailStep::Code { sent_to } => {
                step = step
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(domain::step_up::SIGN_IN_SENT.replace("{email}", sent_to)),
                    )
                    .child(labeled(
                        cx,
                        "Code",
                        glass_input(&self.code, window, cx).web_input(),
                    ))
                    .child(
                        Button::new("login-verify-code")
                            .primary().web_md()
                            .w_full()
                            .label(if signing_in { "Checking…" } else { "Continue" })
                            .loading(signing_in)
                            .disabled(signing_in || self.sending_code)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )
                    .child(
                        h_flex()
                            .gap_4()
                            .justify_center()
                            .child(Self::text_link(
                                "login-resend-code",
                                if self.sending_code {
                                    "Sending code…"
                                } else {
                                    "Resend code"
                                },
                                cx,
                                // The address is unchanged — only the mail
                                // needs redoing.
                                |this, window, cx| this.send_code(window, cx),
                            ))
                            .child(Self::text_link(
                                "login-different-email",
                                "Use a different email",
                                cx,
                                |this, _window, cx| this.set_email_step(EmailStep::Address, cx),
                            )),
                    );
            }
            EmailStep::Name { .. } => {
                step = step
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(NAME_STEP_TITLE),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(NAME_STEP_BODY),
                            ),
                    )
                    .child(labeled(
                        cx,
                        NAME_STEP_LABEL,
                        glass_input(&self.name, window, cx).web_input(),
                    ))
                    .child(
                        Button::new("login-create-account")
                            .primary().web_md()
                            .w_full()
                            .label(NAME_STEP_BUTTON)
                            .loading(signing_in)
                            .disabled(signing_in)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )
                    .child(
                        h_flex().justify_center().child(Self::text_link(
                            "login-name-different-email",
                            "Use a different email",
                            cx,
                            |this, _window, cx| this.set_email_step(EmailStep::Address, cx),
                        )),
                    );
            }
            EmailStep::Password => {
                step = step
                    .child(labeled(
                        cx,
                        "Email",
                        glass_input(&self.email, window, cx).web_input(),
                    ))
                    .child(labeled(
                        cx,
                        "Password",
                        // Web `PasswordInput`: show/hide eye toggle.
                        glass_input(&self.password, window, cx).web_input().mask_toggle(),
                    ))
                    .child(
                        Button::new("login-submit")
                            .primary().web_md()
                            .label(if signing_in { "Checking…" } else { "Continue" })
                            .loading(signing_in)
                            .disabled(signing_in)
                            .w_full()
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )
                    .child(
                        // Web login footer: "Don't have an account? Register".
                        h_flex()
                            .gap_1()
                            .justify_center()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("Don't have an account?")
                            .child(
                                div()
                                    .id("login-register")
                                    .role(gpui::Role::Button)
                                    .aria_label("Register")
                                    .text_color(cx.theme().primary)
                                    .cursor_pointer()
                                    .hover(|style| style.text_decoration_1())
                                    .child("Register")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_register(cx);
                                    })),
                            ),
                    );
            }
        }
        step
    }

    /// A small muted text link (the web footer/"switch method" affordances).
    fn text_link(
        id: &'static str,
        label: impl Into<SharedString>,
        cx: &mut gpui::Context<Self>,
        handler: impl Fn(&mut Self, &mut Window, &mut gpui::Context<Self>) + 'static,
    ) -> impl IntoElement {
        let label: SharedString = label.into();
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .cursor_pointer()
            .hover(|style| style.text_decoration_1())
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| handler(this, window, cx)))
    }

    /// Opener-degradation row: the OAuth URL with a Copy button.
    fn render_copy_url(&self, url: &SharedString, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let url_for_copy = url.clone();
        h_flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .py_1()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .overflow_x_hidden()
                    .child(url.clone()),
            )
            .child(
                crate::surface::glass_pill_button("login-copy-oauth-url", crate::surface::PillSize::Sm, cx)
                    .label("Copy")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            url_for_copy.to_string(),
                        ));
                    })),
            )
    }
}

/// The last OAuth-callback failure. The `crate::oauth` completion runs on the
/// `App` — the window that started the attempt may be gone by the time the
/// browser hands the callback back — so the message rides a global that every
/// live [`LoginView`] adopts through `observe_global`, instead of a view
/// update. Parity with iOS `LoginViewModel.error` / Android
/// `reportLoginError`.
#[derive(Default)]
pub(crate) struct OAuthFailure {
    message: Option<SharedString>,
}

impl Global for OAuthFailure {}

/// Surface `message` on every login surface and reset the pending
/// "Waiting for your browser…" button (the attempt is over).
pub(crate) fn report_oauth_failure(message: impl Into<SharedString>, cx: &mut App) {
    cx.default_global::<OAuthFailure>().message = Some(message.into());
}

/// Human-readable sign-in failure (a bad credential is an HTTP 401 from the
/// sign-in endpoint — see `AuthClient::sign_in_with_password`).
fn sign_in_error_message(err: &api::ApiError) -> String {
    match err {
        api::ApiError::Http { status: 401, .. } | api::ApiError::Unauthorized => {
            "Invalid email or password.".to_string()
        }
        other => format!("Sign-in failed: {other}"),
    }
}

impl Render for LoginView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "LoginView").entered();
        let session = Store::global(cx).session(cx);
        let signing_in = session == SessionPhase::SigningIn;
        let expired = matches!(session, SessionPhase::AuthExpired { .. });

        // EXP-418: while the instance's auth-config fetch is in flight the
        // card shows a spinner — the old "defaults until it lands" approach
        // flashed the password form on every cloud first start (where
        // password auth is off). Only a SETTLED fetch that failed falls back
        // to the defaults (password on, no OAuth) so the form stays usable
        // offline.
        let config_loading = self.config_pending && self.auth_config.is_none();
        let config = self
            .auth_config
            .clone()
            .unwrap_or_else(default_auth_config);

        // -- the form column (web AuthFormShell's children) -----------------
        // EXP-1176: the title lives in the brand head above; the "Sign in or
        // create your account" line is gone (it restated the buttons).
        let mut form = v_flex().w(gpui::px(360.)).gap_4();

        if expired {
            // The dead-token surface: it routed HERE, with the
            // reason visible — not to an empty board.
            form = form.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().warning_foreground)
                    .bg(cx.theme().warning)
                    .px_3()
                    .py_2()
                    .rounded(cx.theme().radius)
                    .child(domain::devices_list::SIGNED_OUT_SESSION),
            );
        }

        // #EDE-226: on Exponential Desktop the shell's Connect is the one
        // sign-in; the app offers the way there.
        let shell_signs_in = crate::session_holder::shell_signs_in();
        if shell_signs_in {
            form = form.child(
                Button::new("login-connect")
                    .primary()
                    .cursor_pointer()
                    .w_full()
                    .label("Connect Exponential")
                    .on_click(|_, _, cx| {
                        if let Err(err) = crate::session_holder::open_connect() {
                            crate::action_error::failed_action("open", "Connect Exponential", Some(err.to_string()), cx);
                        }
                    }),
            );
        }

        // -- self-hosted URL field (cloud needs none) ----------------
        if shell_signs_in {
        } else if let Some(server_input) = self.render_server_input(window, cx) {
            form = form.child(server_input);
        }

        // -- the method list + the revealed email step (per auth-config) ----
        if shell_signs_in {
        } else if config_loading {
            // EXP-1259 D8: the method list's rows as placeholders, so the
            // card doesn't jump when the real list swaps in.
            form = form.child(crate::feedback::skeleton_rows(
                "login-methods-skeleton",
                crate::feedback::SKELETON_ROWS,
                theme::tokens::size::CONTROL_LG,
                cx,
            ));
        } else if let Some(methods) = self.render_methods(&config, signing_in, window, cx) {
            form = form.child(methods);
        }

        // -- copyable-URL degradation --------------------------------
        // INVALID INPUT (FEED-79): the form's own line, 13px rose.
        if let Some(error) = self.error.as_ref().filter(|_| !shell_signs_in) {
            form = form.child(crate::action_error::field_error(error.clone(), cx));
        }
        if let Some(url) = self.copy_url.clone().filter(|_| !shell_signs_in) {
            form = form.child(self.render_copy_url(&url, cx));
        }

        // -- instance toggle (self-host demoted to a small link) -----
        if !shell_signs_in {
            form = form.child(self.render_instance_toggle(cx));
        }
        // #EXP-1727: an account is optional: a Local desktop lives on this
        // machine alone.
        form = gpui::prelude::FluentBuilder::when(form, crate::local_desktops::available(), |form| form.child(
            Button::new("login-local-desktop")
                .ghost()
                .cursor_pointer()
                .w_full()
                .label("Use without an account")
                .on_click(|_, window, cx| {
                    crate::local_desktops::enter_current(cx);
                    window.refresh();
                }),
        ));

        // Web `BrandHeading` (EXP-1176): the 56px mark over the title. The
        // title is 24px on a 32px line, the web `text-2xl` (gpui's `text_2xl`
        // is 21px on the 14px rem).
        let brand = v_flex()
            .gap_3()
            .items_center()
            .justify_center()
            .child(
                Icon::from(ExpIcon::Logo)
                    .with_size(gpui::px(56.))
                    .text_color(cx.theme().foreground),
            )
            .child(
                div()
                    .text_size(gpui::px(24.))
                    .line_height(gpui::px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Continue to Exponential"),
            );

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            // EXP-269: no opaque fill — LoginView renders inside the Shell,
            // whose page gradient already sits behind it. EXP-1176: no card
            // either; the form sits on the gradient under the brand head.
            .text_color(cx.theme().foreground)
            .child(
                v_flex()
                    .gap_6()
                    .items_center()
                    .child(brand)
                    .child(form)
                    .child(legal_footer(cx)),
            )
    }
}

/// The web `AuthFormShell` legal pair ×4: a muted "Privacy · Terms" line
/// under the sign-in list, each word a link to the marketing page.
pub(crate) const PRIVACY_URL: &str = "https://exponential.at/privacy/";
pub(crate) const TERMS_URL: &str = "https://exponential.at/terms/";

pub(crate) fn legal_footer(cx: &App) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let link = move |id: &'static str, label: &'static str, url: &'static str| {
        div()
            .id(id)
            .role(gpui::Role::Link)
            .aria_label(label)
            .cursor_pointer()
            .hover(move |style| style.text_color(foreground).text_decoration_1())
            .child(label)
            .on_click(move |_, _, cx| crate::settings::open_url(cx, url.to_string()))
    };
    h_flex()
        .justify_center()
        .text_xs()
        .text_color(muted)
        .child(link("login-privacy", "Privacy", PRIVACY_URL))
        .child(div().child("\u{a0}·\u{a0}"))
        .child(link("login-terms", "Terms", TERMS_URL))
}

/// The pre-fetch defaults: password on, nothing else. A struct literal, not a
/// `{}` decode: #1080 made `emailOtpEnabled`/`passkeyEnabled` REQUIRED on the
/// wire, so decoding an empty object panics (it took the IDE down on first
/// paint of the login view, 2026-10-16).
fn default_auth_config() -> api::AuthConfig {
    api::AuthConfig {
        password_enabled: true,
        password_reset_enabled: false,
        oidc_providers: Vec::new(),
        google_login_enabled: false,
        apple_login_enabled: false,
        github_enabled: false,
        email_otp_enabled: false,
        passkey_enabled: false,
    }
}

#[cfg(test)]
mod default_auth_config_tests {
    #[test]
    fn the_pre_fetch_defaults_never_panic_and_offer_only_password() {
        let config = super::default_auth_config();
        assert!(config.password_enabled);
        assert!(!config.email_otp_enabled && !config.passkey_enabled);
        assert!(config.oidc_providers.is_empty());
    }
}

fn labeled(cx: &App, label: &'static str, input: Input) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(input)
}

// ---------------------------------------------------------------------------
// EXP-633: auth-config readiness (the capture pipeline's ready handshake)
// ---------------------------------------------------------------------------

/// How many `GET /api/auth-config` fetches are in flight, process-wide.
static CONFIG_PENDING: AtomicUsize = AtomicUsize::new(0);

/// RAII counter for [`CONFIG_PENDING`] — held by the spawned fetch task, so a
/// dropped task (window closed mid-flight) releases it just like a landed one.
struct ConfigPendingGuard;

impl ConfigPendingGuard {
    fn new() -> Self {
        CONFIG_PENDING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for ConfigPendingGuard {
    fn drop(&mut self) {
        CONFIG_PENDING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// EXP-633: no auth-config fetch is in flight, so a signed-out screen shows
/// its real provider buttons rather than the loading placeholder. Read by
/// [`crate::dev_ready`].
pub(crate) fn login_config_settled() -> bool {
    CONFIG_PENDING.load(Ordering::SeqCst) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_method_button_says_sign_in() {
        // EXP-857: the screen's buttons are "Continue with …" (plus the one
        // passkey label) on every client — a drifting label here breaks the
        // byte-identical wording contract.
        let labels = [
            LABEL_CONTINUE_APPLE.to_string(),
            LABEL_CONTINUE_GOOGLE.to_string(),
            oidc_label("Authentik"),
            LABEL_CONTINUE_EMAIL.to_string(),
            LABEL_LOGIN_PASSKEY.to_string(),
        ];
        for label in &labels {
            assert!(!label.contains("Sign in"), "{label}");
            assert!(!label.contains("sign in"), "{label}");
        }
        assert_eq!(oidc_label("Authentik"), "Continue with Authentik");
    }

    /// EXP-1026: the name step's copy, byte-identical with the web
    /// `SIGN_UP_NAME_COPY` (and iOS/Android).
    #[test]
    fn name_step_copy_is_locked() {
        assert_eq!(NAME_STEP_TITLE, "What should we call you?");
        assert_eq!(NAME_STEP_BODY, "This is how your teammates see you.");
        assert_eq!(NAME_STEP_LABEL, "Name");
        assert_eq!(NAME_STEP_PLACEHOLDER, "Your name");
        assert_eq!(NAME_STEP_BUTTON, "Create account");
        assert_eq!(NAME_STEP_EMPTY_ERROR, "Enter your name to continue.");
        assert_eq!(api::login::ASK_NAME_HEADER, "X-Exp-Ask-Name");
        assert_eq!(api::login::NAME_REQUIRED_CODE, "NAME_REQUIRED");
    }

    #[test]
    fn continue_with_email_reveals_codes_before_passwords() {
        // Codes are the primary email method wherever the instance mails
        // them; the password form is the fallback (and the switch target).
        assert_eq!(revealed_email_step(true), EmailStep::Address);
        assert_eq!(revealed_email_step(false), EmailStep::Password);
    }
}
