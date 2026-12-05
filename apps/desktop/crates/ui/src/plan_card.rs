//! EXP-1280 — THE rich plan / question card's interactive half ×4
//! (`packages/domain-contract/fixtures/plan-card.json`; web
//! `packages/ui/src/session-chat-view.tsx` + `ask-card.tsx`). The chat's
//! cards (`crate::session_chat::question_card`), THE plan tab's questions rail, THE ask dock
//! and the session view's TOOL-posted card all paint through here:
//!
//! - the inline Exponential UI surface (`surface` {root, data}) through the
//!   SDK's [`SurfaceView`] with a card host ([`CardSurfaceHost`]: no
//!   transport, `set` the only function, media = `/api/attachments/*` on
//!   the instance with the account's auth + https);
//! - one block per question: the prompt (strong), `chooseOne` /
//!   `chooseAny`, the options as THE option rows (text only) or as picture
//!   TILES ([`crate::controls::choice_tiles`], `plan-card.json` `tiles`),
//!   and the `custom` free-text row (`copy.custom`);
//! - #EXP-2293: a WAITING card is THE decision card's
//!   ([`crate::decision_card`], the band above the composer, and THE plan
//!   page): this file keeps the draft store, the answer path and the
//!   pieces it reuses;
//! - ANSWERED = closed: the picked options highlighted, the rest inert, the
//!   decision label + the feedback.
//!
//! The person's picks live in a window-independent draft store keyed by the
//! card's message id ([`CardDrafts`]); the fields and the surface view are
//! created on the first frame that needs them (`Window::defer`: a card
//! renders with a `&Window`).

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use domain::plan_card::{self as model, AnswerIssue, CardAnswerInput, CardAnswers, OptionRows};
use domain::session_tree::{CardSurface, PlanQuestion, QuestionOption};
use eui_core::host::{media_request, MediaOptions, MediaRequest, UrlPolicy};
use eui_gpui::host::HostPlugin;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{
    div, img, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, Entity, FontWeight,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, SharedString,
    Styled as _, StyledImage as _, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{InputEvent, InputState, TextareaState},
    h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};
use serde_json::{json, Value};

use crate::controls::{ChoiceTile, ChoiceTilesGeometry, TilePicture, WebText as _};
use crate::icons::registry;
use crate::markdown::{ImageCache, ImageSlot};

/// The question card's one "question" in the draft store.
pub(crate) const QUESTION_KEY: &str = "";

// ---------------------------------------------------------------------------
// Pure helpers (tested)
// ---------------------------------------------------------------------------

/// Keep a visible marker for an `upload:<label>` embed whose upload did not land.
pub(crate) fn strip_pending_uploads(markdown: &str) -> String {
    let scheme = &model::PLAN_CARD.upload_scheme;
    let needle = format!("]({scheme}");
    if !markdown.contains(&needle) {
        return markdown.to_string();
    }
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(at) = rest.find(&needle) {
        // The embed's `![` before the `](upload:`, on the same line.
        let head = &rest[..at];
        let open = head.rfind("![").filter(|open| !head[*open..].contains('\n'));
        let close = rest[at + needle.len()..].find(')').map(|end| at + needle.len() + end + 1);
        match (open, close) {
            (Some(open), Some(close)) => {
                out.push_str(&rest[..open]);
                let alt = rest[open + 2..at].split(']').next().unwrap_or_default();
                out.push_str(&format!("**{}: {}**", domain::plan_page::PLAN_PAGE.copy.picture_pending, if alt.trim().is_empty() { "unnamed" } else { alt.trim() }));
                rest = &rest[close..];
            }
            _ => {
                out.push_str(&rest[..at + needle.len()]);
                rest = &rest[at + needle.len()..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The card JSON `answer_issue` reads, rebuilt from a plan row: one page
/// per question (#EXP-2296: `planQuestions` reads the pages).
pub(crate) fn plan_card_json(questions: &[PlanQuestion]) -> Value {
    json!({
        "kind": "plan",
        "pages": questions.iter().map(|question| json!({
            "title": null,
            "text": null,
            "pictures": [],
            "question": {
                "id": question.id,
                "prompt": question.prompt,
                "multi": question.multi,
                "custom": question.custom,
                "options": question.options.iter().map(|option| json!({"label": option.label})).collect::<Vec<_>>(),
            },
        })).collect::<Vec<_>>(),
    })
}

/// The card JSON `answer_issue` reads, rebuilt from a question row.
pub(crate) fn question_card_json(options: &[QuestionOption], multi: bool, custom: bool) -> Value {
    json!({
        "kind": "question",
        "question": "",
        "options": options.iter().map(|option| option.label.clone()).collect::<Vec<_>>(),
        "multi": multi,
        "custom": custom,
    })
}

/// Why APPROVING `answers` cannot go out yet (`None` = fine).
pub(crate) fn approve_issue(questions: &[PlanQuestion], answers: &BTreeMap<String, Vec<String>>) -> Option<AnswerIssue> {
    let input = CardAnswerInput {
        decision: Some("approved".into()),
        answers: Some(CardAnswers::ByQuestion(answers.clone())),
        ..Default::default()
    };
    model::answer_issue(&plan_card_json(questions), &input)
}

/// Why a question card's `labels` cannot go out yet.
pub(crate) fn question_issue(options: &[QuestionOption], multi: bool, custom: bool, labels: &[String]) -> Option<AnswerIssue> {
    let input = CardAnswerInput {
        answers: Some(CardAnswers::Labels(labels.to_vec())),
        ..Default::default()
    };
    model::answer_issue(&question_card_json(options, multi, custom), &input)
}

/// How a question's options render (`optionRows`).
pub(crate) fn option_rows(options: &[QuestionOption]) -> OptionRows {
    let ids: Vec<Option<String>> = options.iter().map(|option| option.attachment_id.clone()).collect();
    model::option_rows(&ids)
}

/// A pick on `label`: single = that label alone (a second press clears
/// it), multi = toggled, kept in OPTION order.
pub(crate) fn toggle_pick(picked: &[String], label: &str, multi: bool, order: &[String]) -> Vec<String> {
    if !multi {
        return if picked.iter().any(|pick| pick == label) {
            Vec::new()
        } else {
            vec![label.to_string()]
        };
    }
    let mut next: Vec<String> = picked.to_vec();
    if let Some(at) = next.iter().position(|pick| pick == label) {
        next.remove(at);
    } else {
        next.push(label.to_string());
    }
    next.sort_by_key(|pick| order.iter().position(|option| option == pick).unwrap_or(usize::MAX));
    next
}

/// A question's answer: the picked labels, then the free text (a single
/// choice takes the free text INSTEAD of a pick).
pub(crate) fn question_answer(picked: &[String], custom_text: &str, multi: bool) -> Vec<String> {
    let text = custom_text.trim();
    if text.is_empty() {
        return picked.to_vec();
    }
    if !multi {
        return vec![text.to_string()];
    }
    let mut out = picked.to_vec();
    out.push(text.to_string());
    out
}

/// A closed question card's picks: `answers`, else a legacy `answer` that
/// names an option.
pub(crate) fn closed_picks(options: &[QuestionOption], answer: Option<&str>, answers: Option<&[String]>) -> Vec<String> {
    if let Some(answers) = answers {
        return answers.to_vec();
    }
    answer
        .filter(|answer| options.iter().any(|option| option.label == *answer))
        .map(|answer| vec![answer.to_string()])
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// The draft store
// ---------------------------------------------------------------------------

/// One card's answer in progress.
#[derive(Default)]
pub(crate) struct CardDraft {
    /// Question id ([`QUESTION_KEY`] on a question card) → picked labels.
    picks: BTreeMap<String, Vec<String>>,
    /// Question id → its free-text field.
    custom: HashMap<String, Entity<InputState>>,
    /// THE feedback field (multi-line, `card.fieldMinHeight`).
    pub(crate) feedback: Option<Entity<TextareaState>>,
    surface: Option<Entity<SurfaceView>>,
    /// #EXP-2374: each page's own view by page index (an entry = attempted;
    /// `None` = it did not parse). Live, never answered.
    page_surfaces: HashMap<usize, Option<Entity<SurfaceView>>>,
    /// A `Window::defer` creating the missing pieces is on its way.
    building: bool,
    /// The surface view was attempted (a surface that does not parse is
    /// never retried).
    surface_tried: bool,
    /// #EXP-2293: the decision card's step (shared with THE plan page;
    /// local, never synced).
    step: usize,
    /// #NEW-146: the surface view is watched ([`watch_surface`]).
    watched: bool,
    /// #EXP-2324 (decision-card.json ATTACH): THE card's ONE strip, staged
    /// from any of its text fields ([`crate::answer_attachments`]).
    pub(crate) attachments: crate::composer_images::PendingImages,
    /// #EXP-2382: the free-text fields of a SINGLE choice (their text takes
    /// the answer INSTEAD of a pick).
    singles: std::collections::HashSet<String>,
    _subscriptions: Vec<Subscription>,
}

impl CardDraft {
    /// #EXP-2324: the card's answer text fields by key: every free-text
    /// row (question id / [`QUESTION_KEY`]), then THE notes
    /// ([`crate::answer_attachments::NOTES_KEY`]).
    pub(crate) fn fields(&self) -> Vec<(String, crate::answer_attachments::AnswerField)> {
        use crate::answer_attachments::{AnswerField, NOTES_KEY};
        let mut keys: Vec<&String> = self.custom.keys().collect();
        keys.sort();
        let mut fields: Vec<(String, AnswerField)> =
            keys.into_iter().map(|key| (key.clone(), AnswerField::Input(self.custom[key].clone()))).collect();
        if let Some(notes) = &self.feedback {
            fields.push((NOTES_KEY.to_string(), AnswerField::Textarea(notes.clone())));
        }
        fields
    }
}

#[derive(Default)]
struct CardDrafts(HashMap<String, CardDraft>);

impl gpui::Global for CardDrafts {}

pub(crate) fn draft<'a>(message_id: &str, cx: &'a App) -> Option<&'a CardDraft> {
    cx.try_global::<CardDrafts>()?.0.get(message_id)
}

pub(crate) fn draft_mut<'a>(message_id: &str, cx: &'a mut App) -> &'a mut CardDraft {
    cx.default_global::<CardDrafts>().0.entry(message_id.to_string()).or_default()
}

/// A sent card's draft goes (its fields, its surface view) once its answer
/// LANDED ([`crate::session_chat::answer_card`]'s success): the card is
/// `Answering…` with its picks still in it, then closed — a refusal (409,
/// 400, the network) re-opens it with everything intact. Never at render
/// time: two views of one id must not fight over it.
pub(crate) fn drop_draft(message_id: &str, cx: &mut App) {
    if cx.try_global::<CardDrafts>().is_some_and(|drafts| drafts.0.contains_key(message_id)) {
        cx.default_global::<CardDrafts>().0.remove(message_id);
    }
}

pub(crate) fn picks(message_id: &str, key: &str, cx: &App) -> Vec<String> {
    draft(message_id, cx).and_then(|draft| draft.picks.get(key).cloned()).unwrap_or_default()
}

/// #EXP-2382 ANSWER MODE: the text of the card's answer field `key` (a
/// free-text row, or THE notes), as the composer and its tap row read it.
pub(crate) fn field_text(message_id: &str, key: &str, cx: &App) -> String {
    if key == crate::answer_attachments::NOTES_KEY {
        return draft(message_id, cx)
            .and_then(|draft| draft.feedback.as_ref())
            .map(|state| state.read(cx).value().to_string())
            .unwrap_or_default();
    }
    custom_text(message_id, key, cx)
}

/// #EXP-2382 ANSWER MODE: the composer's text becomes the field's draft (a
/// single choice's free text replaces its pick, as typing did). `false` =
/// the card has no such field (any more).
pub(crate) fn set_field_text(message_id: &str, key: &str, text: &str, window: &mut Window, cx: &mut App) -> bool {
    let Some(draft) = draft(message_id, cx) else { return false };
    if key == crate::answer_attachments::NOTES_KEY {
        let Some(state) = draft.feedback.clone() else { return false };
        if state.read(cx).value() != text {
            state.update(cx, |state, cx| state.set_value(text.to_string(), window, cx));
        }
        return true;
    }
    let Some(state) = draft.custom.get(key).cloned() else { return false };
    let single = draft.singles.contains(key);
    if state.read(cx).value() != text {
        state.update(cx, |state, cx| state.set_value(text.to_string(), window, cx));
    }
    if single && !text.trim().is_empty() {
        draft_mut(message_id, cx).picks.remove(key);
    }
    true
}

pub(crate) fn custom_text(message_id: &str, key: &str, cx: &App) -> String {
    draft(message_id, cx)
        .and_then(|draft| draft.custom.get(key))
        .map(|state| state.read(cx).value().to_string())
        .unwrap_or_default()
}

/// #EXP-2293: the decision card's step.
pub(crate) fn current_step(message_id: &str, cx: &App) -> usize {
    draft(message_id, cx).map(|draft| draft.step).unwrap_or_default()
}

/// A specimen's draft at rest (the step, the picks), seeded once: never
/// over a draft the person already touched, never a repaint.
pub(crate) fn seed_draft(message_id: &str, step: usize, picks: &[(&str, &[&str])], cx: &mut App) {
    if draft(message_id, cx).is_some() {
        return;
    }
    let draft = draft_mut(message_id, cx);
    draft.step = step;
    for (key, labels) in picks {
        draft.picks.insert(key.to_string(), labels.iter().map(|label| label.to_string()).collect());
    }
}

pub(crate) fn set_step(message_id: &str, step: usize, cx: &mut App) {
    draft_mut(message_id, cx).step = step;
    cx.refresh_windows();
}

pub(crate) fn feedback_text(message_id: &str, cx: &App) -> String {
    draft(message_id, cx)
        .and_then(|draft| draft.feedback.as_ref())
        .map(|state| state.read(cx).value().trim().to_string())
        .unwrap_or_default()
}

/// The surface's data model now (else the card's own `data`).
pub(crate) fn surface_data(message_id: &str, surface: Option<&CardSurface>, cx: &App) -> Option<Value> {
    let surface = surface?;
    if let Some(view) = draft(message_id, cx).and_then(|draft| draft.surface.as_ref()) {
        return Some(view.read(cx).surface().data().clone());
    }
    Some(surface.data.clone().unwrap_or_else(|| json!({})))
}

/// What a card needs built (fields, the surface view).
pub(crate) struct Needs {
    /// `(question key, single choice)` per free-text field.
    pub custom: Vec<(String, bool)>,
    pub feedback: bool,
    pub surface: Option<CardSurface>,
}

/// Create what `needs` lists and is missing, on the next frame.
pub(crate) fn ensure(message_id: &str, needs: Needs, window: &Window, cx: &mut App) {
    let missing = {
        let draft = draft(message_id, cx);
        let has_custom = |key: &str| draft.is_some_and(|draft| draft.custom.contains_key(key));
        needs.custom.iter().any(|(key, _)| !has_custom(key))
            || (needs.feedback && draft.is_none_or(|draft| draft.feedback.is_none()))
            || (needs.surface.is_some() && draft.is_none_or(|draft| !draft.surface_tried))
    };
    if !missing || draft(message_id, cx).is_some_and(|draft| draft.building) {
        return;
    }
    draft_mut(message_id, cx).building = true;
    let id = message_id.to_string();
    window.defer(cx, move |window, cx| {
        build(&id, needs, window, cx);
        cx.refresh_windows();
    });
}

fn build(message_id: &str, needs: Needs, window: &mut Window, cx: &mut App) {
    let copy = model::copy();
    for (key, single) in needs.custom {
        if draft(message_id, cx).is_some_and(|draft| draft.custom.contains_key(&key)) {
            continue;
        }
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(copy.custom.clone()));
        let (id, question) = (message_id.to_string(), key.clone());
        // A single choice takes the free text INSTEAD of a pick.
        let subscription = cx.subscribe(&state, move |state, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                if single && !state.read(cx).value().trim().is_empty() {
                    draft_mut(&id, cx).picks.remove(&question);
                }
                cx.refresh_windows();
            }
        });
        let draft = draft_mut(message_id, cx);
        if single {
            draft.singles.insert(key.clone());
        }
        draft.custom.insert(key, state);
        draft._subscriptions.push(subscription);
    }
    if needs.feedback && draft(message_id, cx).is_none_or(|draft| draft.feedback.is_none()) {
        // #EXP-2293 (decision-card.json): THE notes field of Review.
        let placeholder = domain::decision_card::DECISION_CARD.copy.notes_placeholder.clone();
        let state = cx.new(|cx| crate::controls::web_textarea(2, 6, window, cx).placeholder(placeholder));
        draft_mut(message_id, cx).feedback = Some(state);
    }
    if let Some(surface) = needs.surface {
        if draft(message_id, cx).is_none_or(|draft| !draft.surface_tried) {
            let view = surface_view(message_id, &surface, window, cx);
            let draft = draft_mut(message_id, cx);
            draft.surface = view;
            draft.surface_tried = true;
        }
    }
    draft_mut(message_id, cx).building = false;
}

/// A closed card's surface shows what the person answered: its data model
/// = the stamped `surfaceData` (else the card's own `data`).
pub(crate) fn ensure_closed_surface(message_id: &str, surface: Option<&CardSurface>, surface_data: Option<&Value>, window: &Window, cx: &mut App) {
    let Some(surface) = surface else { return };
    let surface = CardSurface {
        version: surface.version.clone(),
        root: surface.root.clone(),
        data: surface_data.cloned().or_else(|| surface.data.clone()),
    };
    ensure(message_id, Needs { custom: Vec::new(), feedback: false, surface: Some(surface) }, window, cx);
}

// ---------------------------------------------------------------------------
// The inline surface
// ---------------------------------------------------------------------------

/// The card's host: no transport (events stay in the card), `set` the only
/// function (the built-in data write; host calls do nothing), links = in-app
/// and https through THE opener (#EXP-1674, plan-card.json),
/// media = the instance's `/api/attachments/*` with the account's bearer, or
/// any https url.
pub(crate) struct CardSurfaceHost {
    instance: Option<String>,
    token: Option<Arc<dyn api::TokenProvider>>,
    /// The card's team, for `#IDENT` links (`None` = the active team).
    team_id: Option<String>,
    /// #EXP-1674: what `~/x` expands against: the card's team.
    link_base: Option<String>,
}

impl CardSurfaceHost {
    pub(crate) fn new(cx: &App) -> Self {
        let account = sync::Store::try_global(cx).and_then(|_| crate::queries::active_account(cx));
        let token = account.as_ref().and_then(|account| {
            cx.try_global::<crate::session::AuthContext>()
                .map(|auth| auth.auth.token_provider(&account.id))
        });
        Self {
            instance: account.map(|account| account.instance_url),
            token,
            team_id: None,
            link_base: crate::links::team_link_base(None, cx),
        }
    }

    /// #VAPP-258: the host of a text in `team_id` (`None` = the active team).
    pub(crate) fn for_team(team_id: Option<String>, cx: &App) -> Self {
        let link_base = crate::links::team_link_base(team_id.as_deref(), cx);
        Self { team_id, link_base, ..Self::new(cx) }
    }

    /// The host of a card in `session_id`: that session's chat teams.
    pub(crate) fn for_session(session_id: &str, cx: &App) -> Self {
        // #EXP-2079 (`assistant.chatTeams` (1), (7)): the card's chat teams.
        let team_id = crate::session_data::session(session_id, cx).and_then(|row| crate::chat_teams::session_key(&row, cx));
        let link_base = crate::links::team_link_base(team_id.as_deref(), cx);
        Self { team_id, link_base, ..Self::new(cx) }
    }

    /// https, plus the instance's own scheme (a local http stack).
    fn schemes(&self) -> Vec<String> {
        let mut schemes = vec!["https".to_string()];
        if self.instance.as_deref().is_some_and(|url| url.starts_with("http://")) {
            schemes.push("http".to_string());
        }
        schemes
    }

    /// The media policy: https anywhere, plus the instance's own scheme
    /// (a local http instance) for its attachments.
    fn options(&self) -> MediaOptions {
        MediaOptions {
            base_url: self.instance.clone(),
            schemes: Some(self.schemes()),
            allow_private: self.own_private_host(),
            ..Default::default()
        }
    }

    /// VAPP-107: private, loopback and link-local hosts are denied by
    /// default; a self-hosted LAN instance (`http://192.168.1.20:3000`,
    /// `http://localhost:3000`) still serves the card's surface and its
    /// pictures, so the card opts EXACTLY its own API host in — never the
    /// whole LAN (`*`).
    fn own_private_host(&self) -> Option<Vec<String>> {
        own_host(self.instance.as_deref()?).map(|host| vec![host])
    }
}

/// The instance url's host as the URL policy compares it (the WHATWG host,
/// lowercased; an IPv6 host keeps its brackets).
fn own_host(instance: &str) -> Option<String> {
    let host = url::Url::parse(instance).ok()?.host_str()?.to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Whether a surface media `src` may load: an own attachment (relative) or
/// an https url.
pub(crate) fn card_media_allowed(src: &str) -> bool {
    src.starts_with("/api/attachments/") || src.starts_with("https://")
}

impl HostPlugin for CardSurfaceHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        crate::exponential_ui_host::icon_path(name)
    }

    fn url_policy(&self) -> Option<UrlPolicy> {
        Some(UrlPolicy {
            schemes: Some(self.schemes()),
            base_url: self.instance.clone(),
            allow_private: self.own_private_host(),
            link_base: self.link_base.clone(),
            ..Default::default()
        })
    }

    fn media_options(&self) -> MediaOptions {
        self.options()
    }

    fn media_request(&self, src: &str) -> Option<MediaRequest> {
        if !card_media_allowed(src) {
            return None;
        }
        let mut request = media_request(src, &self.options())?;
        if src.starts_with("/api/attachments/") {
            if let Some(token) = self.token.as_ref().and_then(|provider| provider.token()) {
                request.headers.insert("Authorization".into(), format!("Bearer {token}"));
            }
        }
        Some(request)
    }

    fn open_url(&self, url: &str, cx: &mut App) {
        crate::links::open_card_url(url, self.team_id.clone(), cx);
    }

    fn text_links(&self, text: &str, cx: &App) -> Option<Vec<eui_core::host::TextLink>> {
        crate::links::issue_text_links(text, self.team_id.as_deref(), cx)
    }

    /// #VAPP-258: the Markdown host hooks, as the text links: a synced
    /// attachment's probed size and its video / audio / file block.
    fn image_size(&self, src: &str, cx: &App) -> Option<(f32, f32)> {
        crate::links::markdown_image_size(src, cx)
    }

    fn attachment(&self, href: &str, cx: &App) -> Option<eui_gpui::host::MarkdownAttachment> {
        crate::links::markdown_attachment(href, cx)
    }

    /// #EXP-1947 (`image-actions.json` `imageSource`): only the instance's
    /// own attachments, data and local pictures load; another website's
    /// picture is a link, anything else its alt.
    fn image_source(&self, src: &str, alt: &str) -> Option<eui_gpui::host::ImageSourceVerdict> {
        Some(crate::image_actions::source_verdict(src, alt, self.instance.as_deref()))
    }

    /// #EXP-1947: a rendered picture answers THE image menu (Copy image).
    fn has_image_menu(&self, _cx: &App) -> bool {
        true
    }

    fn image_menu(&self, target: eui_gpui::host::ImageTarget, picture: gpui::AnyElement, _window: &mut Window, _cx: &mut App) -> gpui::AnyElement {
        crate::image_actions::eui_image_menu(target, picture)
    }

    /// #FEED-323: an `AudioPlayer` plays INLINE (eui-gpui's `audio`
    /// feature: streamed with the bearer, decoded, the default output), as on
    /// web, iOS and Android. Only a `Video` press reaches here, and it stays
    /// in the app: the default would hand an agent-authored attachment
    /// (fetched with the bearer token) to the system opener.
    fn open_media_file(&self, _path: &std::path::Path, _cx: &mut App) {}

    /// Sandbox: a `FileUpload` never opens the native picker — handled,
    /// with nothing picked (web's inert host).
    fn pick_files(&self, _request: &eui_gpui::host::FilePickRequest, _cx: &mut App) -> bool {
        true
    }
}

fn surface_view(message_id: &str, surface: &CardSurface, window: &mut Window, cx: &mut App) -> Option<Entity<SurfaceView>> {
    let host = Rc::new(CardSurfaceHost::new(cx));
    card_surface_view(&format!("plan-card-{message_id}"), surface, host, window, cx)
}

/// THE plan card surface painter's options (theme exponential, dark, the
/// frame's width, Reduce motion): the card's surface, the surface card's,
/// and #EXP-2067 every Express block surface of a chat. #EXP-2329: the
/// THEMED RENDER's options ([`crate::themed_surface::themed_options`]) with
/// the IDE's own look.
pub(crate) fn surface_options(surface_id: &str, host: Rc<dyn HostPlugin>) -> SurfaceViewOptions {
    crate::themed_surface::themed_options(surface_id, &crate::themed_surface::ThemedLook::ide(), host)
}

/// A card's inline surface (theme exponential, dark, the frame's width)
/// behind `host`: the plan / question card's [`CardSurfaceHost`], the
/// surface card's reply host ([`crate::surface_card`]). `None` when the
/// surface is not 1.0 or its root does not parse. #EXP-2329: THE THEMED
/// RENDER's painter ([`crate::themed_surface::nested_surface_view`]).
pub(crate) fn card_surface_view(
    surface_id: &str,
    surface: &CardSurface,
    host: Rc<dyn HostPlugin>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Entity<SurfaceView>> {
    crate::themed_surface::nested_surface_view(surface, surface_options(surface_id, host), window, cx)
}

/// The surface block: the `Preview` label (medium) ABOVE the surface in
/// its own frame (`card.surface*`; a skeleton-height box until the view
/// exists).
/// A surface that is not A2UI 1.0: THE inline marker in the frame's place.
pub(crate) fn surface_block(message_id: &str, surface: &CardSurface, cx: &App) -> AnyElement {
    surface_frame(message_id, surface, true, false, cx)
}

/// [`surface_block`] with its `Preview` caption optional (#NEW-146: THE
/// elicitation card draws none) and `inert` = read-only (web `inert` +
/// `opacity-80`: an answered elicitation card's surface).
pub(crate) fn surface_frame(message_id: &str, surface: &CardSurface, with_caption: bool, inert: bool, cx: &App) -> AnyElement {
    let view = draft(message_id, cx).and_then(|draft| draft.surface.clone());
    let id = SharedString::from(format!("{}-{message_id}", model::test_ids().surface));
    framed_surface(id, message_id, surface, view, with_caption, inert, cx)
}

/// #EXP-2374 (plan-card.json `pages`): page `index`'s own view in THE card
/// surface frame (the `Preview` caption above), under the page's text and
/// pictures, above its question. Live (built on the next frame, kept in the
/// card's draft) but never answered: only the card surface's data rides
/// `surfaceData`. `inert` = read-only (a decided card).
pub(crate) fn page_surface_block(message_id: &str, index: usize, raw: &Value, inert: bool, window: &Window, cx: &mut App) -> Option<AnyElement> {
    let surface = domain::session_tree::card_surface(Some(raw))?;
    let tried = draft(message_id, cx).is_some_and(|draft| draft.page_surfaces.contains_key(&index));
    if !tried && surface.readable() {
        draft_mut(message_id, cx).page_surfaces.insert(index, None);
        let (id, built) = (message_id.to_string(), surface.clone());
        window.defer(cx, move |window, cx| {
            let host = Rc::new(CardSurfaceHost::new(cx));
            let view = card_surface_view(&format!("plan-card-{id}-page-{index}"), &built, host, window, cx);
            draft_mut(&id, cx).page_surfaces.insert(index, view);
            cx.refresh_windows();
        });
    }
    let view = draft(message_id, cx).and_then(|draft| draft.page_surfaces.get(&index).cloned().flatten());
    let id = SharedString::from(format!("{}-{message_id}-page-{index}", model::test_ids().surface));
    Some(framed_surface(id, &format!("{message_id}-page-{index}"), &surface, view, true, inert, cx))
}

#[allow(clippy::too_many_arguments)] // one frame's facts
fn framed_surface(
    id: SharedString,
    marker_key: &str,
    surface: &CardSurface,
    view: Option<Entity<SurfaceView>>,
    with_caption: bool,
    inert: bool,
    cx: &App,
) -> AnyElement {
    let copy = model::copy();
    let card = model::card();
    if !surface.readable() {
        let marker = crate::surface_card::unread_marker(marker_key, cx);
        return div().mt(px(card.block_gap)).w_full().min_w_0().child(marker).into_any_element();
    }
    v_flex()
        .id(id)
        .mt(px(card.block_gap))
        .w_full()
        .min_w_0()
        .gap(px(card.surface_label_gap))
        .when(with_caption, |block| block.child(caption(&copy.surface, cx).font_weight(FontWeight::MEDIUM)))
        .child(
            div()
                .relative()
                .w_full()
                .min_w_0()
                .p(px(card.surface_padding))
                .rounded(px(card.surface_radius))
                .border_1()
                .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
                .bg(theme::tokens::glass::FILL_ROW.to_hsla())
                .overflow_hidden()
                .map(|frame| match view {
                    Some(view) => frame.child(view),
                    None => frame.min_h(px(48.)),
                })
                // Inert: nothing under the frame takes a press or a hover.
                .when(inert, |frame| {
                    frame.opacity(0.8).child(div().absolute().inset_0().occlude())
                }),
        )
        .into_any_element()
}

/// #NEW-146 (elicitation-card.json): a card whose surface IS its form:
/// the surface view built (live while waiting; at the answered data once
/// closed), with `on_change` run whenever the view repaints (once per
/// built view: the caller compares what it reads).
pub(crate) fn prepare_surface(
    message_id: &str,
    surface: Option<&CardSurface>,
    answered: bool,
    surface_data: Option<&Value>,
    window: &Window,
    cx: &mut App,
) {
    if answered {
        ensure_closed_surface(message_id, surface, surface_data, window, cx);
    } else {
        ensure(message_id, Needs { custom: Vec::new(), feedback: false, surface: surface.cloned() }, window, cx);
    }
}

/// #NEW-146: watch the card's built surface view (`on_change` on every
/// notify of it), once per view; the subscription goes with the draft.
pub(crate) fn watch_surface(message_id: &str, on_change: impl FnMut(Entity<SurfaceView>, &mut App) + 'static, cx: &mut App) {
    let Some(view) = draft(message_id, cx).filter(|draft| !draft.watched).and_then(|draft| draft.surface.clone()) else {
        return;
    };
    let subscription = cx.observe(&view, on_change);
    let draft = draft_mut(message_id, cx);
    draft.watched = true;
    draft._subscriptions.push(subscription);
}

/// #NEW-146: the card's surface data now (the live view's, else the card's
/// own `data`).
pub(crate) fn live_surface_data(message_id: &str, surface: Option<&CardSurface>, cx: &App) -> Option<Value> {
    surface_data(message_id, surface, cx)
}

// ---------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------

pub(crate) fn caption(text: &str, cx: &App) -> gpui::Div {
    div()
        .text_2xs()
        .text_color(cx.theme().muted_foreground)
        .child(SharedString::from(text.to_string()))
}

/// An option's picture through the screen's [`ImageCache`] (cover).
fn picture(attachment_id: &str, images: &Entity<ImageCache>, cx: &mut App) -> AnyElement {
    let url = format!("/api/attachments/{attachment_id}");
    match images.update(cx, |cache, cx| cache.slot(&url, cx)) {
        ImageSlot::Ready(image) => img(image).size_full().object_fit(ObjectFit::Cover).into_any_element(),
        _ => div().size_full().into_any_element(),
    }
}

/// The geometry from `plan-card.json` `tiles`.
fn geometry() -> ChoiceTilesGeometry {
    let tiles = model::tiles();
    ChoiceTilesGeometry {
        columns: tiles.columns.max(1) as usize,
        gap: tiles.gap,
        picture_aspect: tiles.picture_aspect,
        radius: tiles.radius,
        selected_ring: tiles.selected_ring,
        padding: tiles.padding,
        picture_radius: tiles.picture_radius,
        stroke: tiles.stroke,
        placeholder_glyph: tiles.placeholder_glyph,
        label_gap: tiles.label_gap,
        inert_opacity: tiles.inert_opacity,
    }
}

/// A pick toggled on `key`: a single choice's pick clears its free text.
pub(crate) fn pick(message_id: &str, key: &str, label: &str, multi: bool, order: &[String], window: &mut Window, cx: &mut App) {
    let current = picks(message_id, key, cx);
    let next = toggle_pick(&current, label, multi, order);
    let draft = draft_mut(message_id, cx);
    draft.picks.insert(key.to_string(), next);
    if !multi {
        if let Some(state) = draft.custom.get(key).cloned() {
            state.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }
    cx.refresh_windows();
}

/// The options of one question: THE option rows or the tiles; `None`
/// interactive = closed (picked highlighted, the rest inert).
#[allow(clippy::too_many_arguments)] // one question's facts
pub(crate) fn options_block(
    message_id: &str,
    key: &str,
    options: &[QuestionOption],
    multi: bool,
    picked: &[String],
    interactive: bool,
    images: &Entity<ImageCache>,
    cx: &mut App,
) -> AnyElement {
    let ids = model::test_ids();
    let order: Rc<Vec<String>> = Rc::new(options.iter().map(|option| option.label.clone()).collect());
    if option_rows(options) == OptionRows::Tiles {
        let tiles = options
            .iter()
            .map(|option| ChoiceTile {
                label: SharedString::from(option.label.clone()),
                description: option.description.clone().map(SharedString::from),
                picture: Some(match option.attachment_id.as_deref() {
                    Some(id) => TilePicture::Element(picture(id, images, cx)),
                    None => TilePicture::Placeholder(Icon::new(registry::EDITOR_IMAGE)),
                }),
                selected: picked.contains(&option.label),
            })
            .collect();
        let on_pick = interactive.then(|| {
            let (id, key, order) = (message_id.to_string(), key.to_string(), order.clone());
            Rc::new(move |index: usize, window: &mut Window, cx: &mut App| {
                if let Some(label) = order.get(index) {
                    pick(&id, &key, label, multi, &order, window, cx);
                }
            }) as crate::controls::OnTilePick
        });
        return div()
            .mt(px(model::card().options_gap))
            .w_full()
            .child(crate::controls::choice_tiles(
                format!("{}-{message_id}-{key}", ids.tile),
                tiles,
                &geometry(),
                on_pick,
                cx,
            ))
            .into_any_element();
    }
    let mut rows = v_flex().mt(px(model::card().options_gap)).w_full().min_w_0().gap_1();
    for (index, option) in options.iter().enumerate() {
        let selected = picked.contains(&option.label);
        if !interactive {
            rows = rows.child(closed_option(option, selected, cx));
            continue;
        }
        let (id, key, label, order) = (message_id.to_string(), key.to_string(), option.label.clone(), order.clone());
        rows = rows.child(
            crate::steer_viewer::ask_choice_button(
                SharedString::from(format!("{}-{message_id}-{key}-{index}", ids.option)),
                option.label.clone(),
                option.description.clone(),
                selected,
                multi,
                cx,
            )
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                pick(&id, &key, &label, multi, &order, window, cx);
            }),
        );
    }
    rows.into_any_element()
}

/// A closed option row: the leading emerald check on a pick, the rest
/// muted at `card.inertOpacity`; no fill (`plan-card.json` `card`).
fn closed_option(option: &QuestionOption, picked: bool, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let card = model::card();
    gpui_component::h_flex()
        .w_full()
        .min_w_0()
        .min_h(px(card.row_min_height))
        .gap_1p5()
        .items_center()
        .px_3()
        .py_1p5()
        .rounded(px(card.row_radius))
        .when(!picked, |row| row.opacity(card.inert_opacity))
        .child(
            div().w(px(14.)).flex_shrink_0().when(picked, |slot| {
                slot.child(Icon::new(registry::UI_CHECK).xsmall().text_color(theme::tokens::GREEN.to_hsla()))
            }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(if picked { cx.theme().foreground } else { muted })
                .child(SharedString::from(option.label.clone())),
        )
        .into_any_element()
}

/// A plan draft's answers: picks + free text per question, answered only.
pub(crate) fn plan_answers(message_id: &str, questions: &[PlanQuestion], cx: &App) -> BTreeMap<String, Vec<String>> {
    questions
        .iter()
        .filter_map(|question| {
            let answer = question_answer(&picks(message_id, &question.id, cx), &custom_text(message_id, &question.id, cx), question.multi);
            (!answer.is_empty()).then(|| (question.id.clone(), answer))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// The plan card
// ---------------------------------------------------------------------------

/// A plan row's facts.
pub(crate) struct PlanFacts<'a> {
    pub message_id: &'a str,
    pub surface: Option<&'a CardSurface>,
    pub decision: Option<&'a str>,
    pub fresh: bool,
    pub answers: Option<&'a BTreeMap<String, Vec<String>>>,
    pub feedback: Option<&'a str>,
    /// The surface's data model as the person answered it.
    pub surface_data: Option<&'a Value>,
}

/// A decided card's lines: `planDecisionLabel`, then the feedback.
pub(crate) fn closed_decision(facts: &PlanFacts, decision: &str, cx: &App) -> AnyElement {
    let label = domain::ask_dock::plan_decision_label(decision, facts.fresh);
    v_flex()
        .w_full()
        .min_w_0()
        .child(crate::steer_viewer::ask_resolved_line(Some(&label), false, cx))
        .when_some(facts.feedback, |column, feedback| {
            column.child(
                div()
                    .id(SharedString::from(format!("{}-{}", model::test_ids().feedback, facts.message_id)))
                    .mt_1()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(model::copy().feedback_line(feedback))),
            )
        })
        .into_any_element()
}

pub(crate) fn send_plan(message_id: &str, decision: &str, fresh: bool, questions: &[PlanQuestion], surface: Option<&CardSurface>, cx: &mut App) {
    let answers = plan_answers(message_id, questions, cx);
    if decision == "approved" && approve_issue(questions, &answers).is_some() {
        return;
    }
    // #EXP-2293 (decision-card.json Review): the notes go with either decision.
    let feedback = feedback_text(message_id, cx);
    let input = api::sessions::AnswerInput {
        message_id: message_id.to_string(),
        decision: Some(decision.to_string()),
        fresh: fresh.then_some(true),
        feedback: (!feedback.is_empty()).then_some(feedback),
        answers: (!answers.is_empty()).then(|| json!(answers)),
        surface_data: surface_data(message_id, surface, cx),
        ..Default::default()
    };
    crate::answer_attachments::answer(input, cx);
}

// ---------------------------------------------------------------------------
// The question card
// ---------------------------------------------------------------------------

/// A question row's facts.
pub(crate) struct QuestionFacts<'a> {
    pub message_id: &'a str,
    pub options: &'a [QuestionOption],
    pub multi: bool,
    pub custom: bool,
    pub surface: Option<&'a CardSurface>,
    pub answer: Option<&'a str>,
    pub answers: Option<&'a [String]>,
    pub surface_data: Option<&'a Value>,
    pub answered: bool,
}

/// Builds what a question card's form needs, or a closed card's surface.
pub(crate) fn prepare_question(facts: &QuestionFacts, window: &Window, cx: &mut App) {
    if !facts.answered {
        ensure(
            facts.message_id,
            Needs {
                custom: if facts.custom { vec![(QUESTION_KEY.to_string(), !facts.multi)] } else { Vec::new() },
                feedback: false,
                surface: facts.surface.cloned(),
            },
            window,
            cx,
        );
    } else {
        ensure_closed_surface(facts.message_id, facts.surface, facts.surface_data, window, cx);
    }
}

/// The question's surface, choose caption, options and free-text row.
pub(crate) fn question_content(facts: &QuestionFacts, interactive: bool, images: &Entity<ImageCache>, window: &Window, cx: &mut App) -> (Vec<AnyElement>, Vec<String>) {
    let message_id = facts.message_id;
    let mut content: Vec<AnyElement> = Vec::new();
    if let Some(surface) = facts.surface {
        content.push(surface_block(message_id, surface, cx));
    }
    let picked = if facts.answered {
        closed_picks(facts.options, facts.answer, facts.answers)
    } else {
        picks(message_id, QUESTION_KEY, cx)
    };
    if facts.multi && !facts.answered && !facts.options.is_empty() {
        content.push(div().mt_2().child(caption(&model::copy().choose_any, cx)).into_any_element());
    }
    if !facts.options.is_empty() {
        content.push(
            div()
                .w_full()
                .child(options_block(message_id, QUESTION_KEY, facts.options, facts.multi, &picked, interactive, images, cx))
                .into_any_element(),
        );
    }
    // #EXP-2404 ONE ANSWER PATH: the free-text row is THE answer tap row
    // (the band card's); a tap brings this card open to the band's front and
    // THE composer answers it from the card's ONE draft.
    if interactive && facts.custom {
        content.push(
            div()
                .mt_1()
                .w_full()
                .child(crate::decision_card::answer_row(message_id, QUESTION_KEY, &domain::plan_card::PLAN_CARD.copy.custom, None, cx))
                .into_any_element(),
        );
    }
    (content, picked)
}

/// The question card IN THE TRANSCRIPT (N-12): the surface and the options
/// (`content`), then the closed line, the answering line or nothing
/// (`controls`). A pending card the viewer may answer lives in THE Dock
/// ([`question_sheet`]); FEED-140: with `answer` the inline card answers
/// too (the same draft), else it is read-only.
pub(crate) fn question_parts(facts: &QuestionFacts, answer: bool, images: &Entity<ImageCache>, window: &Window, cx: &mut App) -> (Vec<AnyElement>, AnyElement) {
    let answering = crate::session_chat::answering(facts.message_id, cx);
    let interactive = answer && !facts.answered && !answering;
    prepare_question(facts, window, cx);
    let (content, picked) = question_content(facts, interactive, images, window, cx);
    let controls = if facts.answered {
        closed_answer(facts, &picked, cx)
    } else if answering {
        crate::session_chat::card_answering(cx)
    } else if interactive {
        h_flex().mt_3().w_full().child(answer_button(facts, cx)).into_any_element()
    } else {
        div().into_any_element()
    };
    (content, controls)
}

/// An answered card's line: the picks are highlighted above; a free-text
/// answer (or a legacy card's answer naming no option) reads as THE closed
/// line.
pub(crate) fn closed_answer(facts: &QuestionFacts, picked: &[String], cx: &App) -> AnyElement {
    let free: Vec<&String> = picked
        .iter()
        .filter(|pick| !facts.options.iter().any(|option| option.label == **pick))
        .collect();
    if picked.is_empty() || facts.options.is_empty() {
        crate::steer_viewer::ask_resolved_line(facts.answer, false, cx)
    } else if !free.is_empty() {
        let text = free.iter().map(|pick| pick.as_str()).collect::<Vec<_>>().join(&model::PLAN_CARD.answer_text.joiner);
        crate::steer_viewer::ask_resolved_line(Some(&text), false, cx)
    } else {
        div().into_any_element()
    }
}

/// The question card's labels now: picks + free text.
pub(crate) fn question_labels(facts: &QuestionFacts, cx: &App) -> Vec<String> {
    question_answer(&picks(facts.message_id, QUESTION_KEY, cx), &custom_text(facts.message_id, QUESTION_KEY, cx), facts.multi)
}

fn answer_button(facts: &QuestionFacts, cx: &mut App) -> AnyElement {
    let labels = question_labels(facts, cx);
    let blocked = question_issue(facts.options, facts.multi, facts.custom, &labels).is_some();
    let id = facts.message_id.to_string();
    let surface = facts.surface.cloned();
    let options = facts.options.to_vec();
    let (multi, custom) = (facts.multi, facts.custom);
    Button::new(SharedString::from(format!("chat-question-{}-answer", facts.message_id)))
        .primary()
        .small()
        .cursor_pointer()
        .label(model::copy().answer.clone())
        .disabled(blocked)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let labels = question_answer(&picks(&id, QUESTION_KEY, cx), &custom_text(&id, QUESTION_KEY, cx), multi);
            if question_issue(&options, multi, custom, &labels).is_some() {
                return;
            }
            let input = api::sessions::AnswerInput {
                message_id: id.clone(),
                answer: Some(labels.join(&model::PLAN_CARD.answer_text.joiner)),
                answers: Some(json!(labels)),
                surface_data: surface_data(&id, surface.as_ref(), cx),
                ..Default::default()
            };
            crate::answer_attachments::answer(input, cx);
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    /// #EXP-1698: a long free answer wraps inside the card.
    #[gpui::test]
    #[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
    fn a_long_free_answer_wraps_inside_the_card(cx: &mut gpui::TestAppContext) {
        struct Card;
        impl gpui::Render for Card {
            fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let answer = "Wait for Apple. Keep watching App Store Connect with your own Monitor and roll out once it is ready. ".repeat(4);
                div().w(px(300.)).child(crate::steer_viewer::ask_resolved_line(Some(&answer), false, cx))
            }
        }
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (_view, cx) = cx.add_window_view(|_, _| Card);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let text = cx.debug_bounds("ask-resolved-text").expect("the answer is drawn");
        assert!(f32::from(text.size.width) <= 300., "{:?}", text.size);
        assert!(f32::from(text.size.height) > 40., "it wraps: {:?}", text.size);
    }

    use super::*;

    /// #EXP-2404 ONE ANSWER PATH: the transcript's inline question card
    /// draws THE answer tap row (no field of its own); a press brings the
    /// card to the band's front and asks THE composer to answer it.
    #[gpui::test]
    #[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
    fn a_tap_on_the_inline_free_text_row_enters_answer_mode(cx: &mut gpui::TestAppContext) {
        struct Inline {
            images: Entity<ImageCache>,
        }
        impl gpui::Render for Inline {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let options = [QuestionOption { label: "Token".into(), description: None, attachment_id: None }];
                let facts = QuestionFacts {
                    message_id: "q-inline",
                    options: &options,
                    multi: false,
                    custom: true,
                    surface: None,
                    answer: None,
                    answers: None,
                    surface_data: None,
                    answered: false,
                };
                let (content, controls) = question_parts(&facts, true, &self.images, window, cx);
                div().w(px(480.)).children(content).child(controls)
            }
        }
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (_view, cx) = cx.add_window_view(|_, cx| Inline { images: cx.new(|_| ImageCache::new(None)) });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let selector = format!("{}-q-inline-{QUESTION_KEY}", domain::decision_card::DECISION_CARD.test_ids.answer_field);
        let row = cx.debug_bounds(Box::leak(selector.into_boxed_str())).expect("the inline card draws THE answer tap row");
        cx.simulate_click(row.center(), gpui::Modifiers::default());
        cx.update(|_, cx| {
            assert_eq!(crate::decision_card::open_front(&["other", "q-inline"], cx).as_deref(), Some("q-inline"), "the card comes to the band's front");
            let request = crate::answer_mode::take_request(|id| id == "q-inline", cx).expect("THE composer is asked to answer");
            assert_eq!(request.key, QUESTION_KEY);
        });
    }

    /// #EXP-2404 pictures: the transcript's inline question card with THE
    /// answer tap row (placeholder, then the card draft's text the composer
    /// typed). Run with `EXP_ANSWER_SHOTS=/tmp/answer cargo test -p ui --
    /// --ignored inline_answer_row_pictures --nocapture`.
    #[test]
    #[ignore]
    fn inline_answer_row_pictures() {
        let dir = std::env::var("EXP_ANSWER_SHOTS").expect("EXP_ANSWER_SHOTS = the output folder");
        struct Inline {
            images: Entity<ImageCache>,
        }
        impl gpui::Render for Inline {
            fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let options = [
                    QuestionOption { label: "Battle.net token".into(), description: None, attachment_id: None },
                    QuestionOption { label: "Password + authenticator".into(), description: None, attachment_id: None },
                ];
                let facts = QuestionFacts {
                    message_id: "q-inline",
                    options: &options,
                    multi: false,
                    custom: true,
                    surface: None,
                    answer: None,
                    answers: None,
                    surface_data: None,
                    answered: false,
                };
                let (content, controls) = question_parts(&facts, true, &self.images, window, cx);
                let body = v_flex()
                    .w_full()
                    .child(div().text_sm().text_color(cx.theme().foreground).child("Which login flow should the bot use for the WoW account?"))
                    .children(content)
                    .child(controls);
                div()
                    .size_full()
                    .p_6()
                    .bg(cx.theme().background)
                    .child(div().w(px(560.)).child(crate::steer_viewer::ask_card_chrome_with(false, None, None, None, None, body, cx)))
            }
        }
        let mut cx = gpui::HeadlessAppContext::with_platform(crate::test_text_system(), std::sync::Arc::new(crate::shell_bench::Assets), gpui_platform::current_headless_renderer);
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let window = cx
            .open_window(gpui::size(px(620.), px(300.)), |_, cx| cx.new(|cx| Inline { images: cx.new(|_| ImageCache::new(None)) }))
            .expect("a headless window");
        let frames = |cx: &mut gpui::HeadlessAppContext| {
            for _ in 0..4 {
                cx.update_window(window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .expect("a frame draws");
                cx.run_until_parked();
            }
        };
        frames(&mut cx);
        cx.capture_screenshot(window.into()).expect("a capture").save(format!("{dir}/desktop-inline-answer-row.png")).expect("saved");
        cx.update_window(window.into(), |_, window, cx| {
            assert!(set_field_text("q-inline", QUESTION_KEY, "Use the launcher's token, fall back to the authenticator after a day.", window, cx), "the draft field");
        })
        .expect("typed");
        frames(&mut cx);
        cx.capture_screenshot(window.into()).expect("a capture").save(format!("{dir}/desktop-inline-answer-row-draft.png")).expect("saved");
    }

    /// Sandbox: the card's host plays no media and opens no picker (web's
    /// inert host) — a `Video` / `AudioPlayer` press and a `FileUpload`
    /// do nothing.
    #[gpui::test]
    async fn the_card_host_is_inert_for_media_and_uploads(cx: &mut gpui::TestAppContext) {
        let host = CardSurfaceHost { instance: None, token: None, team_id: None, link_base: None };
        let request = eui_gpui::host::FilePickRequest {
            surface_id: "s".into(),
            component_id: "upload".into(),
            accept: None,
            multiple: false,
        };
        let handled = cx.update(|cx| host.pick_files(&request, cx));
        assert!(handled, "handled with nothing picked: the native picker never opens");
        cx.update(|cx| host.open_media_file(std::path::Path::new("/tmp/never-opened.mp4"), cx));
    }

    fn option(label: &str, attachment: Option<&str>) -> QuestionOption {
        QuestionOption {
            label: label.into(),
            description: None,
            attachment_id: attachment.map(str::to_string),
        }
    }

    fn question(id: &str, multi: bool, custom: bool, labels: &[&str]) -> PlanQuestion {
        PlanQuestion {
            id: id.into(),
            prompt: format!("{id}?"),
            multi,
            custom,
            options: labels.iter().map(|label| option(label, None)).collect(),
        }
    }

    #[test]
    fn a_pending_upload_shows_the_pending_marker() {
        assert_eq!(
            strip_pending_uploads("# Plan\n\n![before](/api/attachments/a1)\n\n![after](upload:after)\n\nEnd"),
            "# Plan\n\n![before](/api/attachments/a1)\n\n**Picture upload pending: after**\n\nEnd"
        );
        assert_eq!(strip_pending_uploads("![](upload:x)"), "**Picture upload pending: unnamed**");
        assert_eq!(strip_pending_uploads("no pictures"), "no pictures");
        assert_eq!(strip_pending_uploads("a ](upload:x) b"), "a ](upload:x) b");
    }

    #[test]
    fn picks_toggle_single_and_multi() {
        let order: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        assert_eq!(toggle_pick(&[], "b", false, &order), ["b"]);
        assert_eq!(toggle_pick(&["b".into()], "a", false, &order), ["a"]);
        assert!(toggle_pick(&["b".into()], "b", false, &order).is_empty());
        assert_eq!(toggle_pick(&["c".into()], "a", true, &order), ["a", "c"]);
        assert_eq!(toggle_pick(&["a".into(), "c".into()], "a", true, &order), ["c"]);
    }

    #[test]
    fn free_text_answers() {
        assert_eq!(question_answer(&["a".into()], "  ", false), ["a"]);
        assert_eq!(question_answer(&["a".into()], "mine", false), ["mine"]);
        assert_eq!(question_answer(&["a".into()], "mine", true), ["a", "mine"]);
    }

    #[test]
    fn approving_waits_on_every_question() {
        let questions = vec![question("a", false, false, &["x", "y"]), question("b", true, true, &["p"])];
        let mut answers = BTreeMap::new();
        answers.insert("a".to_string(), vec!["x".to_string()]);
        assert_eq!(approve_issue(&questions, &answers), Some(AnswerIssue::Missing));
        assert_eq!(AnswerIssue::Missing.copy(), "Answer every question to approve");
        answers.insert("b".to_string(), vec!["p".to_string(), "free".to_string()]);
        assert_eq!(approve_issue(&questions, &answers), None);
        assert_eq!(approve_issue(&[], &BTreeMap::new()), None, "a plain plan approves at once");
    }

    #[test]
    fn question_cards_need_an_answer() {
        let options = vec![option("x", None), option("y", None)];
        assert_eq!(question_issue(&options, false, true, &[]), Some(AnswerIssue::Missing));
        assert_eq!(question_issue(&options, false, false, &["z".into()]), Some(AnswerIssue::Unknown));
        assert_eq!(question_issue(&options, true, false, &["x".into(), "y".into()]), None);
    }

    #[test]
    fn options_with_a_picture_are_tiles() {
        assert_eq!(option_rows(&[option("a", None)]), OptionRows::List);
        assert_eq!(option_rows(&[option("a", None), option("b", Some("att"))]), OptionRows::Tiles);
    }

    #[test]
    fn closed_picks_read_answers_then_a_matching_answer() {
        let options = vec![option("Web", None), option("iOS", None)];
        assert_eq!(closed_picks(&options, Some("Web, iOS"), Some(&["Web".into(), "iOS".into()])), ["Web", "iOS"]);
        assert_eq!(closed_picks(&options, Some("Web"), None), ["Web"]);
        assert!(closed_picks(&options, Some("Only on staging"), None).is_empty());
    }

    #[test]
    fn surface_media_is_attachments_or_https() {
        assert!(card_media_allowed("/api/attachments/a1"));
        assert!(card_media_allowed("https://example.com/x.png"));
        assert!(!card_media_allowed("http://example.com/x.png"));
        assert!(!card_media_allowed("file:///etc/passwd"));
        assert!(!card_media_allowed("/api/other"));
    }

    /// VAPP-107: a self-hosted LAN instance still serves the card its own
    /// attachments and links; the opt-in is exactly its own host, never
    /// the rest of the LAN.
    #[test]
    fn a_lan_instance_opts_exactly_its_own_host_in() {
        use eui_core::host::decide_url;
        let host = CardSurfaceHost { instance: Some("http://192.168.1.20:3000".into()), token: None, team_id: None, link_base: None };
        let media = |src: &str| media_request(src, &host.options()).map(|request| request.url);
        assert_eq!(media("/api/attachments/a1").as_deref(), Some("http://192.168.1.20:3000/api/attachments/a1"));
        assert_eq!(media("http://192.168.1.21:3000/api/attachments/a1"), None, "a neighbour on the LAN stays denied");
        assert_eq!(media("http://127.0.0.1/x.png"), None);
        let policy = host.url_policy();
        assert!(decide_url(policy.as_ref(), "/api/attachments/a1").allowed);
        assert!(!decide_url(policy.as_ref(), "http://10.0.0.1/").allowed);
        let local = CardSurfaceHost { instance: Some("http://localhost:3000".into()), token: None, team_id: None, link_base: None };
        assert_eq!(local.own_private_host(), Some(vec!["localhost".to_string()]));
        let cloud = CardSurfaceHost { instance: Some("https://app.exponential.at".into()), token: None, team_id: None, link_base: None };
        assert!(!decide_url(cloud.url_policy().as_ref(), "http://192.168.1.20/").allowed);
    }
}
