//! The device-setup block's cards (EXP-1169), one spec with the web
//! `components/device-setup.tsx` and the two natives.
//!
//! The SERVER card is the same component on all four clients: header (server
//! icon + the getting-started server title), the server description, then
//! the install command in a box with an icon-only copy control. The command
//! carries a freshly minted one-time `EXP_INSTALL_TOKEN`
//! (`devices.createInstallToken`, reminted on expiry) so the new daemon signs
//! itself in; until the token lands, or when minting fails, the box holds the
//! plain command and the CLI prints a device code instead. Copying the
//! command reveals the one field that approves such a code in place (the
//! same claim + approve calls as the web `/auth/device` page).
//!
//! #EXP-2175 (runner-settings.json `onboarding`): under the two cards,
//! [`RunnerSwitches`] holds one "Run CI on this computer" switch per own
//! desktop/server device (`domain::ci_run::runner_onboarding_rows`), writing
//! the same `ci.setRunner` as the device's runner section.
//!
//! #EXP-2369: the cloud card ([`crate::cloud_device::CloudCard`]) goes FIRST
//! in the block, on this file's [`card_shell`] + [`card_header`].
//!
//! Hosts: the "Add device" dialog ([`crate::machines::open_add_server_dialog`],
//! which also shows [`desktop_card`] above it) and the onboarding wizard's
//! devices step (server card only: the user is already on the desktop app).
//!
//! The strings in [`copy`] are drift-gated: the web
//! `device-setup-copy.test.ts` reads this file and matches every literal.

use std::time::Duration;

use gpui::{
    div, App, AppContext as _, ClipboardItem, Entity, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    v_flex, ActiveTheme as _, Disableable as _, Icon,
};

use crate::controls::{glass_input, WebControl as _};
use crate::icons::registry;
use crate::queries;
use crate::session::AuthContext;

/// The card's words, byte-identical with web `DEVICE_SETUP_COPY`.
pub(crate) mod copy {
    pub const COPY_COMMAND: &str = "Copy install command";
    pub const CODE_LABEL: &str = "If the CLI shows a code, enter it here";
    pub const CODE_PLACEHOLDER: &str = "XXXX-XXXX";
    pub const APPROVE: &str = "Approve";
    pub const APPROVED: &str = "Code approved. The CLI signs in within a few seconds.";
    pub const CODE_USED: &str = "That code has already been used. Run the login command again.";
    pub const CODE_EXPIRED: &str =
        "That code has expired. Run the login command again to get a new one.";
    pub const CODE_INVALID: &str =
        "That code isn't valid. Check for typos, or run the login command again.";
    pub const CODE_OTHER_ACCOUNT: &str = "This code was requested from a different account.";
    pub const FAILED: &str = "Something went wrong. Try again.";
}

/// How long the copy control shows the check after a click.
const COPIED_FLASH: Duration = Duration::from_millis(1_500);

const INSTALL_PREFIX: &str = "curl -fsSL https://exponential.at/install.sh |";

// ---------------------------------------------------------------------------
// Pure helpers (unit-tested)
// ---------------------------------------------------------------------------

/// The install command as it goes to the clipboard: ONE line (web
/// `buildServerInstallSnippet`). The script is served by the cloud marketing
/// site for every instance, so the command always names its instance.
pub(crate) fn install_command(origin: &str, token: Option<&str>) -> String {
    let token_part = token
        .map(|token| format!(" EXP_INSTALL_TOKEN={token}"))
        .unwrap_or_default();
    format!("{INSTALL_PREFIX} EXP_INSTANCE={origin}{token_part} sh")
}

/// The same command on fixed lines for the box (never a horizontal scroll).
pub(crate) fn install_command_lines(origin: &str, token: Option<&str>) -> Vec<String> {
    match token {
        Some(token) => vec![
            INSTALL_PREFIX.to_string(),
            format!("  EXP_INSTANCE={origin} \\"),
            format!("  EXP_INSTALL_TOKEN={token} sh"),
        ],
        None => vec![
            INSTALL_PREFIX.to_string(),
            format!("  EXP_INSTANCE={origin} sh"),
        ],
    }
}

/// Web `normalizeUserCode`: uppercase, A-Z and 0-9 only, at most 8, the dash
/// after the 4th only once a 5th exists (so backspacing over it deletes).
pub(crate) fn normalize_user_code(input: &str) -> String {
    let bare: String = input
        .chars()
        .map(|c| c.to_ascii_uppercase())
        .filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        .take(8)
        .collect();
    if bare.len() >= 5 {
        format!("{}-{}", &bare[..4], &bare[4..])
    } else {
        bare
    }
}

/// A complete code: 8 characters once the dash is stripped.
pub(crate) fn is_complete_user_code(code: &str) -> bool {
    code.chars().filter(|c| *c != '-').count() == 8
}

/// Web `deviceErrorMessage`, keyed by the RFC 8628 `error` field.
pub(crate) fn device_error_message(error: &str) -> &'static str {
    match error {
        "expired_token" => copy::CODE_EXPIRED,
        "invalid_request" | "invalid_grant" => copy::CODE_INVALID,
        "access_denied" => copy::CODE_OTHER_ACCOUNT,
        _ => copy::FAILED,
    }
}

/// The approve flow over its two answers: the claim GET, then (only when the
/// code is still pending) the approve POST. `Err` = the sentence to show.
pub(crate) fn approval_outcome(
    claim: Result<api::login::DeviceCodeAnswer, api::ApiError>,
    approve: impl FnOnce() -> Result<api::login::DeviceCodeAnswer, api::ApiError>,
) -> Result<(), &'static str> {
    use api::login::DeviceCodeAnswer;
    match claim {
        Err(_) => return Err(copy::FAILED),
        Ok(DeviceCodeAnswer::Refused { error }) => return Err(device_error_message(&error)),
        Ok(DeviceCodeAnswer::Accepted { status }) => {
            if matches!(status.as_deref(), Some("approved") | Some("denied")) {
                return Err(copy::CODE_USED);
            }
        }
    }
    match approve() {
        Err(_) => Err(copy::FAILED),
        Ok(DeviceCodeAnswer::Refused { error }) => Err(device_error_message(&error)),
        Ok(DeviceCodeAnswer::Accepted { .. }) => Ok(()),
    }
}

/// How long until a token minted with `expires_at` (ISO-8601) lapses; `None`
/// when the stamp does not parse (the token then simply stays).
fn remint_delay(expires_at: &str, now: chrono::DateTime<chrono::Utc>) -> Option<Duration> {
    let expires = chrono::DateTime::parse_from_rfc3339(expires_at).ok()?;
    let millis = (expires.with_timezone(&chrono::Utc) - now)
        .num_milliseconds()
        .max(0);
    Some(Duration::from_millis(millis as u64))
}

// ---------------------------------------------------------------------------
// The desktop card (Add device dialog only)
// ---------------------------------------------------------------------------

/// Card header: concept icon + title (every card of the block).
pub(crate) fn card_header(icon: crate::icons::ExpIcon, title: impl Into<SharedString>) -> impl IntoElement {
    h_flex()
        .gap_2()
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(Icon::new(icon).size_4().flex_shrink_0())
        .child(title.into())
}

fn card_description(text: &'static str, cx: &App) -> impl IntoElement {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// #EXP-2502 (one card level): every block is a plain SECTION of its host's
/// card (the team-setup step card, the Add device dialog), never a card of
/// its own (web `device-setup.tsx`).
pub(crate) fn card_shell() -> gpui::Div {
    div().w_full().min_w_0().flex().flex_col().gap_3()
}

/// The desktop card's secondary button (web `device-setup.tsx`).
pub(crate) const ALL_PLATFORMS: &str = "All platforms";

/// The desktop download card: header, description, the download buttons.
pub(crate) fn desktop_card(cx: &App) -> impl IntoElement {
    use crate::getting_started::copy as gs;
    card_shell()
        .child(card_header(registry::UI_DEVICE, gs::DESKTOP_TITLE))
        .child(card_description(gs::DESKTOP_DESCRIPTION, cx))
        .child(
            // The web card ×4: the primary download for THIS OS, then the
            // outline "All platforms" (the releases page).
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(
                    Button::new("device-setup-download")
                        .primary()
                        .web_sm()
                        .icon(Icon::new(registry::UI_DOWNLOAD))
                        .label(gs::DESKTOP_ACTION)
                        .on_click(|_, _, cx| {
                            crate::settings::open_url(cx, crate::machines::desktop_download_url());
                        }),
                )
                .child(
                    Button::new("device-setup-all-platforms")
                        .outline()
                        .web_sm()
                        .label(ALL_PLATFORMS)
                        .on_click(|_, _, cx| {
                            crate::settings::open_url(
                                cx,
                                crate::machines::DESKTOP_RELEASES_URL.to_string(),
                            );
                        }),
                ),
        )
}

// ---------------------------------------------------------------------------
// The server card
// ---------------------------------------------------------------------------

pub(crate) struct ServerCard {
    /// The one-time install token, once minted (`None` = plain command).
    token: Option<String>,
    /// Bumped per mint, so a stale answer never lands.
    mint_generation: u64,
    _mint: Option<Task<()>>,
    _remint: Option<Task<()>>,
    /// The copy control shows the check while true.
    copied_flash: bool,
    _flash: Option<Task<()>>,
    /// The code field exists only once the command was copied.
    copied_once: bool,
    code: Entity<InputState>,
    busy: bool,
    error: Option<SharedString>,
    approved: bool,
    _subscriptions: Vec<Subscription>,
}

impl ServerCard {
    pub(crate) fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let code =
            cx.new(|cx| InputState::new(window, cx).placeholder(copy::CODE_PLACEHOLDER));
        let subscriptions = vec![cx.subscribe_in(
            &code,
            window,
            |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let value = this.code.read(cx).value().to_string();
                    let normalized = normalize_user_code(&value);
                    if normalized != value {
                        this.code
                            .update(cx, |state, cx| state.set_value(normalized, window, cx));
                    }
                    this.error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.approve(cx),
                _ => {}
            },
        )];
        let mut this = Self {
            token: None,
            mint_generation: 0,
            _mint: None,
            _remint: None,
            copied_flash: false,
            _flash: None,
            copied_once: false,
            code,
            busy: false,
            error: None,
            approved: false,
            _subscriptions: subscriptions,
        };
        this.mint(cx);
        this
    }

    /// Mint a token off the UI thread. Every failure (offline, 429) is
    /// silent: the box keeps the plain command.
    fn mint(&mut self, cx: &mut gpui::Context<Self>) {
        self.mint_generation = self.mint_generation.wrapping_add(1);
        let generation = self.mint_generation;
        self._remint = None;
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        self._mint = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::devices::create_install_token(&trpc) })
                .await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                if this.mint_generation != generation {
                    return;
                }
                match result {
                    Ok(minted) => {
                        this.token = Some(minted.token);
                        this.schedule_remint(&minted.expires_at, cx);
                    }
                    Err(err) => {
                        log::debug!("[ui] devices.createInstallToken failed: {err}");
                        this.token = None;
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Remint once the token lapses, so the box never shows a dead command.
    fn schedule_remint(&mut self, expires_at: &str, cx: &mut gpui::Context<Self>) {
        let Some(delay) = remint_delay(expires_at, chrono::Utc::now()) else {
            return;
        };
        self._remint = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this: &mut Self, cx| this.mint(cx));
        }));
    }

    fn copy_command(&mut self, cx: &mut gpui::Context<Self>) {
        let origin = crate::machines::server_install_origin(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(install_command(
            &origin,
            self.token.as_deref(),
        )));
        self.copied_once = true;
        self.copied_flash = true;
        self._flash = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FLASH).await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.copied_flash = false;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn approve(&mut self, cx: &mut gpui::Context<Self>) {
        let code = self.code.read(cx).value().to_string();
        if self.busy || self.approved || !is_complete_user_code(&code) {
            return;
        }
        let Some((instance_url, token, client)) = credentials(cx) else {
            crate::action_error::failed_action("approve", "the code", Some(copy::FAILED.into()), cx);
            return;
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    approval_outcome(client.claim_device_code(&instance_url, &token, &code), || {
                        client.approve_device_code(&instance_url, &token, &code)
                    })
                })
                .await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.busy = false;
                match result {
                    Ok(()) => this.approved = true,
                    // FEED-79: a request that failed is the toast (Retry
                    // approves again); a code the server refused (expired,
                    // invalid, used, another account's) is about the INPUT,
                    // so it stays under the field.
                    Err(message) if message == copy::FAILED => {
                        let view = cx.entity().downgrade();
                        crate::action_error::failed_action_with_retry(
                            "approve",
                            "the code",
                            Some(message.into()),
                            move |_, cx| {
                                let _ = view.update(cx, |this, cx| this.approve(cx));
                            },
                            cx,
                        );
                    }
                    Err(message) => this.error = Some(message.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The install command: mono lines, the copy control in the top-right
    /// corner (#EXP-2502: no box).
    fn command_box(&self, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let origin = crate::machines::server_install_origin(cx);
        let lines = install_command_lines(&origin, self.token.as_deref());
        let glyph = if self.copied_flash {
            registry::UI_CHECK
        } else {
            registry::UI_COPY
        };
        // #EXP-2502: plain mono lines, no box of their own.
        div()
            .relative()
            .py_1p5()
            .pr_8()
            .text_xs()
            .font_family(theme::terminal::FONT_FAMILY)
            .text_color(cx.theme().foreground)
            .child(v_flex().children(lines.into_iter().map(SharedString::from)))
            .child(
                div().absolute().top_1().right_1().child(
                    // EXP-862: a copy glyph on a row is ghost chrome, not a circle.
                    crate::controls::ghost_icon_button(
                        "device-setup-copy",
                        Icon::new(glyph),
                        cx,
                    )
                    .tooltip(copy::COPY_COMMAND)
                    .on_click(cx.listener(|this, _, _, cx| this.copy_command(cx))),
                ),
            )
    }
}

impl Render for ServerCard {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "ServerCard").entered();
        use crate::getting_started::copy as gs;
        let mut card = card_shell()
            .child(card_header(registry::UI_SERVER, gs::SERVER_TITLE))
            .child(card_description(gs::SERVER_DESCRIPTION, cx))
            .child(self.command_box(cx));
        if self.approved {
            card = card.child(div().text_sm().child(copy::APPROVED));
        } else if self.copied_once {
            let incomplete = !is_complete_user_code(&self.code.read(cx).value());
            let mut form = v_flex()
                .gap_2()
                .child(div().text_sm().child(copy::CODE_LABEL))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div().flex_1().min_w_0().child(
                                glass_input(&self.code, window, cx)
                                    .web_input()
                                    .font_family(theme::terminal::FONT_FAMILY),
                            ),
                        )
                        .child(
                            Button::new("device-setup-approve")
                                .primary()
                                .cursor_pointer()
                                .web_sm()
                                .label(copy::APPROVE)
                                .loading(self.busy)
                                .disabled(self.busy || incomplete)
                                .on_click(cx.listener(|this, _, _, cx| this.approve(cx))),
                        ),
                );
            if let Some(error) = self.error.clone() {
                form = form.child(crate::action_error::field_error(error, cx));
            }
            card = card.child(form);
        }
        card
    }
}

// ---------------------------------------------------------------------------
// The runner switches (#EXP-2175)
// ---------------------------------------------------------------------------

/// A switch's change event: the prefix + the device ROW id.
const RUNNER_EVENT_PREFIX: &str = "runner-onboarding.";

/// The switches as ONE genUI document (runner-settings.json `onboarding`):
/// per row a Section titled with the device label, the notice Alert (the
/// runner section's copy) when not null, then a SettingsRow holding the
/// Switch. `None` = no rows, nothing drawn.
pub(crate) fn runner_switches_tree(rows: &[domain::ci_run::RunnerOnboardingRow]) -> Option<serde_json::Value> {
    use domain::ci_run as model;
    use serde_json::json;
    if rows.is_empty() {
        return None;
    }
    let sections: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| {
            let id = format!("runner-onboarding-{}", row.device_id);
            let mut children = Vec::new();
            if let Some(notice) = row.notice {
                let key = format!("notice.{}", notice.id());
                // #EXP-2511 (one card level): an inline row of the host card
                // (the type's glyph and tone, the title over the muted
                // message), never a framed Alert (web `runnerInlineNotice`).
                let nid = format!("{id}-notice");
                let warning = model::runner_copy(&format!("{key}.type")) == "warning";
                children.push(json!({
                    "id": nid,
                    "component": "Box",
                    "style": {"display": "flex", "flexDirection": "row", "alignItems": "flex-start", "gap": "$spacing.sm", "paddingHorizontal": "$spacing.lg"},
                    "children": [
                        {"id": format!("{nid}-icon"), "component": "Icon", "props": {"name": if warning { "ui-warning" } else { "ui-info" }, "size": "sm", "tone": if warning { "warning" } else { "info" }}},
                        {"id": format!("{nid}-body"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": "$spacing.xxs", "flexGrow": 1, "minWidth": 0}, "children": [
                            {"id": format!("{nid}-title"), "component": "Text", "props": {"text": model::runner_copy(&format!("{key}.title")), "variant": "label"}},
                            {"id": format!("{nid}-message"), "component": "Text", "props": {"text": model::runner_copy(&format!("{key}.message")), "variant": "muted"}},
                        ]},
                    ],
                }));
            }
            children.push(json!({
                "id": format!("{id}-row"),
                "component": "SettingsRow",
                // The switch trails its label on every width (never its own line).
                "props": {"label": model::runner_onboarding_label(), "stackBelow": "never"},
                "children": [{
                    "id": format!("{id}-switch"),
                    "component": "Switch",
                    "props": {"label": "", "name": format!("{id}-switch"), "checked": row.checked, "disabled": row.disabled},
                    "on": {"change": {"event": {"name": format!("{RUNNER_EVENT_PREFIX}{}", row.device_id)}}},
                }],
            }));
            json!({"id": id, "component": "Section", "props": {"title": row.title}, "children": children})
        })
        .collect();
    Some(json!({
        "id": "runner-onboarding",
        "component": "Stack",
        "props": {"direction": "vertical", "gap": "md", "align": "stretch"},
        "children": sections,
    }))
}

/// The caller's own listed devices, desktops before servers (the block's
/// card order), each kind in sync order.
fn own_setup_devices(cx: &App) -> Vec<domain::rows::DeviceRow> {
    let Some(store) = sync::Store::try_global(cx) else { return Vec::new() };
    let Some(me) = queries::active_account(cx).map(|account| account.user_id) else { return Vec::new() };
    let devices = store.collections().devices.read(cx);
    let mut own: Vec<domain::rows::DeviceRow> = devices
        .iter()
        .filter(|row| row.user_id.as_deref() == Some(me.as_str()) && !row.is_space())
        .cloned()
        .collect();
    own.sort_by_key(|row| row.kind.as_deref() != Some("desktop"));
    own
}

/// The device-setup block's runner switches (under its two cards).
pub(crate) struct RunnerSwitches {
    view: Entity<eui_gpui::view::SurfaceView>,
    last: serde_json::Value,
    /// Checked as last written here (row id), until the row echoes it.
    pending: std::collections::HashMap<String, bool>,
    _subscriptions: Vec<Subscription>,
}

impl RunnerSwitches {
    pub(crate) fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let on_action: std::rc::Rc<dyn Fn(eui_gpui::host::ActionEvent, &mut App)> = std::rc::Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_action(event, cx));
        });
        let view = crate::ci_run::mount("runner-onboarding", on_action, window, cx);
        let mut subscriptions = Vec::new();
        if let Some(store) = sync::Store::try_global(cx) {
            subscriptions.push(cx.observe(&store.collections().devices.clone(), |_, _, cx| cx.notify()));
        }
        Self { view, last: serde_json::Value::Null, pending: Default::default(), _subscriptions: subscriptions }
    }

    fn rows(&mut self, cx: &App) -> Vec<domain::ci_run::RunnerOnboardingRow> {
        let mut rows = domain::ci_run::runner_onboarding_rows(&own_setup_devices(cx));
        self.pending.retain(|id, checked| rows.iter().any(|row| &row.device_id == id && row.checked != *checked));
        for row in &mut rows {
            if let Some(checked) = self.pending.get(&row.device_id) {
                row.checked = *checked;
            }
        }
        rows
    }

    fn on_action(&mut self, event: eui_gpui::host::ActionEvent, cx: &mut gpui::Context<Self>) {
        let Some(row_id) = event.name.strip_prefix(RUNNER_EVENT_PREFIX).map(str::to_string) else { return };
        let Some(device) = own_setup_devices(cx).into_iter().find(|row| row.id == row_id) else { return };
        // The runner section's settings-of and its enabled-switch rule.
        let current = domain::ci_run::runner_settings(device.runner.as_ref());
        let current = match self.pending.get(&row_id) {
            Some(checked) => domain::ci_run::RunnerSettings { enabled: *checked, ..current },
            None => current,
        };
        let (next, _) = crate::ci_run::runner_settings_after(&current, crate::ci_run::EVENT_ENABLED, &event.context);
        let Some(next) = next else { return };
        let Some(trpc) = queries::trpc_client(cx) else { return };
        self.pending.insert(row_id.clone(), next.enabled);
        cx.notify();
        let write = crate::ci_run::runner_write(&device, &next);
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { api::ci::set_runner(&trpc, &write) }).await;
            if let Err(err) = result {
                let _ = this.update(cx, |this: &mut Self, cx| {
                    this.pending.remove(&row_id);
                    crate::action_error::failed_action_err("save", "the CI runner", &err, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for RunnerSwitches {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "RunnerSwitches").entered();
        let rows = self.rows(cx);
        match runner_switches_tree(&rows) {
            Some(tree) => {
                crate::ci_run::show(&self.view, &mut self.last, tree, cx);
                div().w_full().min_w_0().child(self.view.clone())
            }
            None => div(),
        }
    }
}

/// The signed-in account's instance, session token and auth client.
fn credentials(cx: &App) -> Option<(String, String, std::sync::Arc<api::AuthClient>)> {
    let auth = cx.try_global::<AuthContext>()?;
    let account = queries::active_account(cx)?;
    let token = auth.auth.token(&account.id)?;
    Some((account.instance_url, token, auth.client.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::login::DeviceCodeAnswer;

    const ORIGIN: &str = "https://app.exponential.at";

    #[test]
    fn device_setup_install_command_is_one_line() {
        assert_eq!(
            install_command(ORIGIN, Some("expi_abc")),
            "curl -fsSL https://exponential.at/install.sh | EXP_INSTANCE=https://app.exponential.at EXP_INSTALL_TOKEN=expi_abc sh"
        );
        assert_eq!(
            install_command(ORIGIN, None),
            "curl -fsSL https://exponential.at/install.sh | EXP_INSTANCE=https://app.exponential.at sh"
        );
    }

    #[test]
    fn device_setup_install_command_lines_are_fixed() {
        assert_eq!(
            install_command_lines(ORIGIN, Some("expi_abc")),
            vec![
                "curl -fsSL https://exponential.at/install.sh |".to_string(),
                "  EXP_INSTANCE=https://app.exponential.at \\".to_string(),
                "  EXP_INSTALL_TOKEN=expi_abc sh".to_string(),
            ]
        );
        assert_eq!(
            install_command_lines(ORIGIN, None),
            vec![
                "curl -fsSL https://exponential.at/install.sh |".to_string(),
                "  EXP_INSTANCE=https://app.exponential.at sh".to_string(),
            ]
        );
    }

    #[test]
    fn device_setup_normalizes_user_codes() {
        assert_eq!(normalize_user_code("zp3hv7hk"), "ZP3H-V7HK");
        assert_eq!(normalize_user_code("zp3h"), "ZP3H");
        assert_eq!(normalize_user_code("ZP3H-"), "ZP3H");
        assert_eq!(normalize_user_code("zp3hv"), "ZP3H-V");
        assert_eq!(normalize_user_code("ZP3H-V7HK99"), "ZP3H-V7HK");
        // Idempotent: the field re-normalizes its own output on every change.
        assert_eq!(normalize_user_code("ZP3H-V7HK"), "ZP3H-V7HK");
    }

    #[test]
    fn device_setup_code_completeness() {
        assert!(is_complete_user_code("ZP3H-V7HK"));
        assert!(is_complete_user_code("ZP3HV7HK"));
        assert!(!is_complete_user_code("ZP3H-V7H"));
        assert!(!is_complete_user_code("ZP3H"));
        assert!(!is_complete_user_code(""));
    }

    #[test]
    fn device_setup_maps_device_errors() {
        assert_eq!(device_error_message("expired_token"), copy::CODE_EXPIRED);
        assert_eq!(device_error_message("invalid_request"), copy::CODE_INVALID);
        assert_eq!(device_error_message("invalid_grant"), copy::CODE_INVALID);
        assert_eq!(device_error_message("access_denied"), copy::CODE_OTHER_ACCOUNT);
        assert_eq!(device_error_message("slow_down"), copy::FAILED);
        assert_eq!(device_error_message(""), copy::FAILED);
    }

    fn accepted(status: Option<&str>) -> Result<DeviceCodeAnswer, api::ApiError> {
        Ok(DeviceCodeAnswer::Accepted { status: status.map(str::to_string) })
    }

    fn refused(error: &str) -> Result<DeviceCodeAnswer, api::ApiError> {
        Ok(DeviceCodeAnswer::Refused { error: error.to_string() })
    }

    #[test]
    fn device_setup_approval_outcomes() {
        assert_eq!(approval_outcome(accepted(Some("pending")), || accepted(None)), Ok(()));
        assert_eq!(
            approval_outcome(accepted(Some("approved")), || panic!("no approve")),
            Err(copy::CODE_USED)
        );
        assert_eq!(
            approval_outcome(accepted(Some("denied")), || panic!("no approve")),
            Err(copy::CODE_USED)
        );
        assert_eq!(
            approval_outcome(refused("invalid_request"), || panic!("no approve")),
            Err(copy::CODE_INVALID)
        );
        assert_eq!(
            approval_outcome(accepted(Some("pending")), || refused("expired_token")),
            Err(copy::CODE_EXPIRED)
        );
        assert_eq!(
            approval_outcome(accepted(Some("pending")), || refused("access_denied")),
            Err(copy::CODE_OTHER_ACCOUNT)
        );
        let offline = || {
            Err(api::ApiError::Transport {
                message: "down".to_string(),
                offline: true,
            })
        };
        assert_eq!(approval_outcome(offline(), || panic!("no approve")), Err(copy::FAILED));
        assert_eq!(approval_outcome(accepted(Some("pending")), offline), Err(copy::FAILED));
    }

    /// #EXP-2175: one Section per row, its Alert only with a notice, then
    /// the labelled SettingsRow's Switch carrying the row's state.
    #[test]
    fn device_setup_runner_switches_tree() {
        use domain::ci_run::{RunnerNotice, RunnerOnboardingRow};
        assert_eq!(runner_switches_tree(&[]), None);
        let rows = vec![
            RunnerOnboardingRow { device_id: "d1".into(), title: "mint".into(), notice: None, checked: true, disabled: false },
            RunnerOnboardingRow { device_id: "d2".into(), title: "MacBook".into(), notice: Some(RunnerNotice::Unsupported), checked: false, disabled: true },
        ];
        let tree = runner_switches_tree(&rows).unwrap();
        let sections = tree["children"].as_array().unwrap();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0]["component"], "Section");
        assert_eq!(sections[0]["props"]["title"], "mint");
        assert_eq!(sections[0]["children"].as_array().unwrap().len(), 1);
        let row = &sections[0]["children"][0];
        assert_eq!(row["component"], "SettingsRow");
        assert_eq!(row["props"]["label"], "Run CI on this computer");
        assert!(row["props"].get("description").is_none());
        assert_eq!(row["children"][0]["props"]["checked"], true);
        assert_eq!(row["children"][0]["on"]["change"]["event"]["name"], "runner-onboarding.d1");
        // #EXP-2511: the notice is an inline row, never a framed Alert.
        assert_eq!(sections[1]["children"][0]["component"], "Box");
        assert_eq!(sections[1]["children"][0]["children"][0]["props"]["name"], "ui-info");
        assert_eq!(row["props"]["stackBelow"], "never");
        assert_eq!(sections[1]["children"][1]["children"][0]["props"]["disabled"], true);
    }

    #[test]
    fn device_setup_remints_at_expiry() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-02T12:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert_eq!(
            remint_delay("2026-10-02T12:15:00.000Z", now),
            Some(Duration::from_secs(900))
        );
        assert_eq!(remint_delay("2026-10-02T11:00:00Z", now), Some(Duration::ZERO));
        assert_eq!(remint_delay("garbage", now), None);
    }
}
