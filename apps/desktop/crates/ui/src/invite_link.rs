//! The onboarding wizard's invite step body (EXP-725) — mint one team invite
//! link and copy it.
//!
//! Deliberately NOT the Settings → Members invite block: this is the
//! first-run control, so it carries no email field, no pending list and no
//! revoke.

use gpui::{
    div, IntoElement, ParentElement, Render, SharedString, Styled, Window,
};
use gpui_component::{
    button::Button, clipboard::Clipboard, h_flex, v_flex, ActiveTheme as _, Disableable as _,
};

use crate::controls::WebControl as _;
use crate::icons::registry;
use crate::onboarding::copy;
use crate::queries;

/// Emitted once a link exists — the wizard flips its footer from "skip" to
/// "continue" on it.
pub(crate) struct InviteMinted;

pub struct InviteLinkPanel {
    team_id: String,
    invite_url: Option<SharedString>,
    generating: bool,
}

impl gpui::EventEmitter<InviteMinted> for InviteLinkPanel {}

impl InviteLinkPanel {
    pub(crate) fn new(team_id: String, _cx: &mut gpui::Context<Self>) -> Self {
        Self { team_id, invite_url: None, generating: false }
    }

    fn generate(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.generating {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        let Some(account) = queries::active_account(cx) else {
            return;
        };
        let base = account.instance_url;
        let team_id = self.team_id.clone();

        self.generating = true;
        cx.notify();

        cx.spawn_in(window, async move |this, window| {
            let result = window
                .background_executor()
                .spawn(async move {
                    api::teams::team_invites_create(
                        &trpc,
                        &team_id,
                        api::teams::TeamRole::Member,
                        None,
                        api::teams::InviteExtras::default(),
                    )
                })
                .await;
            let _ = this.update_in(window, |this: &mut Self, _, cx| {
                this.generating = false;
                match result {
                    Ok(out) => {
                        this.invite_url = Some(format!("{base}/invite/{}", out.token).into());
                        cx.emit(InviteMinted);
                    }
                    // FEED-79: the error toast; Retry mints again.
                    Err(err) => {
                        let panel = cx.entity().downgrade();
                        crate::action_error::failed_action_with_retry(
                            "create",
                            "the invite link",
                            crate::action_error::action_error_description(&err),
                            move |window, cx| {
                                let _ = panel.update(cx, |this, cx| this.generate(window, cx));
                            },
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for InviteLinkPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "InviteLinkPanel").entered();
        let mut column = v_flex().gap_3();
        if let Some(url) = &self.invite_url {
            column = column.child(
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
                            .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
                            .text_xs()
                            .font_family(theme::terminal::FONT_FAMILY)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(url.clone()),
                    )
                    .child(
                        Clipboard::new("invite-copy")
                            .value(url.clone())
                            .tooltip(copy::INVITE_COPY),
                    ),
            );
        }
        column = column.child(
            h_flex().child(
                // EXP-1557 (web parity): the link concept web draws
                // (`editor-link`), at the footer's size (web's default `md`).
                Button::new("invite-generate")
                    .outline()
                    .web_md()
                    .icon(registry::EDITOR_LINK)
                    .label(copy::INVITE_GENERATE)
                    .loading(self.generating)
                    .disabled(self.generating)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.generate(window, cx);
                    })),
            ),
        );
        column.into_any_element()
    }
}
