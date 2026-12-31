//! #EXP-2298 (`packages/domain-contract/fixtures/team-setup.json`, the
//! `$comment` is the spec): the ONE team-setup flow on the desktop — the
//! first sign-up (`first`), the team switcher's New team (`newTeam`) and
//! joining (`join`). The pure rules live in [`domain::team_setup`]; this is
//! the screen.
//!
//! The wizard owns the window (the [`crate::onboarding::OnboardingView`]
//! hosts it instead of the rail + dock). Its steps are catalog documents
//! (Stepper, Input, Switch, ChipInput, Row, Checkbox, Badge, Alert,
//! Avatar…) drawn by eUI, so the screen reads the same as web, iOS and
//! Android; two steps embed the desktop's own native blocks: the board step
//! the EXP-862 board form ([`CreateBoardDialogView`]), the devices step THIS
//! device's readiness ([`DoctorPanel`]) above the share rows (servers only:
//! `devices.setShared` shares only server machines) and, while the person
//! owns no server, the device-setup server card.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use domain::device_sandbox::{sandbox_doctor_state, SandboxBadge};
use domain::team_setup::{
    self as spec, copy, copy_with, device_rows, done_rows, offers_copy_from, parse_invite_emails, primary_label,
    resume_step, setup_steps, slug_preview, stepper_steps, test_id, ResumeSignals, SetupDevice, SetupEntry,
    SetupResult, SetupStep,
};
use eui_gpui::host::{ActionEvent, HostPlugin};
use eui_gpui::view::SurfaceView;
use gpui::{div, px, AnyWindowHandle, App, AppContext as _, ClipboardItem, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window};
use gpui_component::{v_flex, ActiveTheme as _};
use serde_json::{json, Value};
use sync::Store;

use crate::create_board_dialog::{BoardCreated, CreateBoardDialogView};
use crate::queries;
use crate::settings::doctor_section::DoctorPanel;

/// How the run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SetupOutcome {
    /// Open this team (the done step's Open, or newTeam's close after the
    /// team exists). `complete` = stamp onboarding complete.
    Open { team_id: Option<String> },
    /// newTeam's close before the team exists: back where the person was.
    Cancelled,
}

/// Emitted once when the run ends.
pub(crate) struct SetupClosed(pub SetupOutcome);
impl gpui::EventEmitter<SetupClosed> for TeamSetupView {}

/// The join step's preview.
#[derive(Clone, Debug)]
enum JoinPreview {
    None,
    Loading,
    Ready(api::teams::TeamInviteOut),
    Expired(String),
    Used(String),
}

/// The picked team image: what goes up after teams.create, and the preview
/// the row draws (a `data:` url, a small PNG; an SVG as it is).
#[derive(Clone)]
struct PickedImage {
    filename: String,
    content_type: String,
    bytes: std::sync::Arc<Vec<u8>>,
    preview: String,
}

/// Reads a picked file; a refusal is the server's own sentence.
fn pick_team_image(path: &std::path::Path) -> anyhow::Result<PickedImage> {
    let (filename, content_type, bytes) = crate::markdown::image_paste::read_any_file(path)?;
    if let Some(refusal) = crate::settings::team_general::team_image_refusal(&content_type, bytes.len()) {
        anyhow::bail!(refusal);
    }
    use base64::Engine as _;
    let encode = |mime: &str, bytes: &[u8]| format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
    let preview = if content_type == "image/svg+xml" {
        encode(&content_type, &bytes)
    } else {
        // Contain, like the server's own square (nothing is cropped).
        let side = domain::team_setup::team_image_mark_size() as u32 * 2;
        let picture = image::load_from_memory(&bytes)?.thumbnail(side, side);
        let mut png = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut png, image::ImageFormat::Png)?;
        encode("image/png", png.get_ref())
    };
    Ok(PickedImage { filename, content_type, bytes: std::sync::Arc::new(bytes), preview })
}

/// The documents' host: the IDE's icons, the instance's own pictures (the
/// card host's media rule) and the picked image's `data:` preview.
struct SetupHost {
    on_action: Rc<dyn Fn(ActionEvent, &mut App)>,
    media: crate::plan_card::CardSurfaceHost,
}

impl HostPlugin for SetupHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        crate::exponential_ui_host::icon_path(name)
    }

    /// The Icon ladder ends under the two marks: an `xl` brand mark or team
    /// glyph fills its box (every other size is the ladder's).
    fn icon_element(&self, name: &str, size: f32, color: gpui::Hsla, _cx: &App) -> Option<gpui::AnyElement> {
        let side = match name {
            "brand-exponential" => BRAND_MARK_PX as f32,
            _ if name == domain::team_image::TEAM_IMAGE.mark.glyph => spec::team_image_mark_size() as f32,
            _ => return None,
        };
        if size < ICON_XL_PX {
            return None;
        }
        let glyph = self.icon(name)?;
        Some(gpui::svg().path(glyph).size(px(side)).flex_shrink_0().text_color(color).into_any_element())
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        let (on_action, event) = (self.on_action.clone(), event.clone());
        cx.defer(move |cx| on_action(event, cx));
    }

    fn media_allowed(&self, src: &str) -> bool {
        src.starts_with("data:image/") || crate::plan_card::card_media_allowed(src)
    }

    fn media_options(&self) -> eui_core::host::MediaOptions {
        let mut options = self.media.media_options();
        options.schemes.get_or_insert_with(Vec::new).push("data".to_string());
        options
    }

    fn media_request(&self, src: &str) -> Option<eui_core::host::MediaRequest> {
        if src.starts_with("data:image/") {
            return eui_core::host::media_request(src, &self.media_options());
        }
        self.media.media_request(src)
    }
}

/// One invite chip's refusal.
type ChipErrors = HashMap<String, String>;

pub(crate) struct TeamSetupView {
    entry: SetupEntry,
    step: SetupStep,
    /// newTeam: the team the person came from (copy-from source).
    source_team: Option<(String, String)>,
    /// The team this run set up (created, joined or resumed).
    team_id: Option<String>,
    team_name: String,
    /// The welcome page picked Join (Back returns to the welcome page).
    from_welcome: bool,
    busy: bool,
    // team step
    name: String,
    image: Option<PickedImage>,
    /// The uploaded image's url, until the team row syncs it.
    uploaded_icon: Option<String>,
    copy_from: bool,
    // board step
    board_created: bool,
    board_form: Option<(String, Entity<CreateBoardDialogView>)>,
    // people step
    chips: Vec<String>,
    chip_errors: ChipErrors,
    people: Option<Vec<api::teams::SetupPerson>>,
    ticked_people: HashSet<String>,
    invite_url: Option<String>,
    copied: bool,
    // devices step
    ticked_devices: Option<Vec<String>>,
    doctor: Option<Entity<DoctorPanel>>,
    server_card: Option<Entity<crate::device_setup::ServerCard>>,
    /// #EXP-2369: the devices step's cloud card.
    cloud_card: Option<Entity<crate::cloud_device::CloudCard>>,
    // join step
    token: String,
    joined: bool,
    preview: JoinPreview,
    result: SetupResult,
    head: Entity<SurfaceView>,
    title: Entity<SurfaceView>,
    body: Entity<SurfaceView>,
    foot: Entity<SurfaceView>,
    head_last: Value,
    title_last: Value,
    body_last: Value,
    foot_last: Value,
    data_last: Value,
    window: AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

impl TeamSetupView {
    /// `team_id` = an existing team to resume on (`first` resumed, a claimed
    /// email invite's `join`); `token` = a pending invite (`join`);
    /// `source_team` = newTeam's source.
    pub(crate) fn new(
        entry: SetupEntry,
        team_id: Option<String>,
        token: Option<String>,
        source_team: Option<String>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        let weak = cx.entity().downgrade();
        let on_action: Rc<dyn Fn(ActionEvent, &mut App)> = Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_action(event, cx));
        });
        let host = Rc::new(SetupHost { on_action, media: crate::plan_card::CardSurfaceHost::new(cx) });
        let head = crate::ci_run::mount_host("team-setup-head", host.clone(), window, cx);
        let title = crate::ci_run::mount_host("team-setup-title", host.clone(), window, cx);
        let body = crate::ci_run::mount_host(test_id("frame"), host.clone(), window, cx);
        let foot = crate::ci_run::mount_host("team-setup-foot", host, window, cx);
        let store = Store::global(cx).clone();
        let subscriptions = store.observe_collections(cx);
        let collections = store.collections();
        let source_team = source_team.and_then(|id| {
            collections.teams.read(cx).get(&id).map(|team| (team.id.clone(), team.name.clone()))
        });
        let team_name = team_id
            .as_deref()
            .and_then(|id| collections.teams.read(cx).get(id).map(|team| team.name.clone()))
            .unwrap_or_default();
        let mut this = Self {
            entry,
            step: setup_steps(entry).first().copied().unwrap_or(SetupStep::Done),
            source_team,
            team_id: team_id.clone(),
            team_name: team_name.clone(),
            from_welcome: false,
            busy: false,
            name: String::new(),
            image: None,
            uploaded_icon: None,
            copy_from: true,
            board_created: false,
            board_form: None,
            chips: Vec::new(),
            chip_errors: HashMap::new(),
            people: None,
            ticked_people: HashSet::new(),
            invite_url: None,
            copied: false,
            ticked_devices: None,
            doctor: None,
            server_card: None,
            cloud_card: None,
            token: token.clone().unwrap_or_default(),
            joined: false,
            preview: JoinPreview::None,
            result: SetupResult { team: team_name, ..SetupResult::default() },
            head,
            title,
            body,
            foot,
            head_last: Value::Null,
            title_last: Value::Null,
            body_last: Value::Null,
            foot_last: Value::Null,
            data_last: Value::Null,
            window: window.window_handle(),
            _subscriptions: subscriptions,
        };
        if let Some(team_id) = team_id {
            // A wizard opened on an existing team resumes after its team.
            this.joined = entry == SetupEntry::Join;
            let signals = this.resume_signals(&team_id, cx);
            this.go(resume_step(entry, signals), cx);
        } else if token.is_some() {
            this.preview(cx);
        }
        this
    }

    /// The run has its team (created, joined or resumed).
    pub(crate) fn has_team(&self) -> bool {
        self.team_id.is_some()
    }

    /// `resumeCases`' signals for `team_id`.
    fn resume_signals(&self, team_id: &str, cx: &App) -> ResumeSignals {
        let collections = Store::global(cx).collections();
        let me = queries::active_account(cx).map(|a| a.user_id).unwrap_or_default();
        let has_board = !collections.boards_in_team(team_id, cx).is_empty();
        let members = collections.team_members.read(cx).iter().filter(|m| m.team_id == team_id).count();
        let invites = collections.team_invites.read(cx).iter().any(|i| i.team_id == team_id && i.accepted_at.is_none());
        let own: Vec<_> = collections
            .devices
            .read(cx)
            .iter()
            .filter(|d| d.user_id.as_deref() == Some(me.as_str()) && !d.is_space())
            .cloned()
            .collect();
        let shared = own.iter().any(|d| d.shared_team_ids.iter().any(|t| t == team_id));
        ResumeSignals {
            has_board,
            has_people: members > 1 || invites,
            has_devices: shared || (self.entry == SetupEntry::First && !own.is_empty()),
        }
    }

    // -- navigation ---------------------------------------------------------

    /// DEV-ONLY (`EXP_DEV_ONBOARDING`): open the run on `step`.
    pub(crate) fn jump(&mut self, step: SetupStep, cx: &mut gpui::Context<Self>) {
        if step == SetupStep::Join {
            self.entry = SetupEntry::Join;
            self.from_welcome = true;
        }
        self.go(step, cx);
    }

    fn go(&mut self, step: SetupStep, cx: &mut gpui::Context<Self>) {
        self.step = step;
        self.busy = false;
        if step == SetupStep::People && self.entry == SetupEntry::NewTeam && self.people.is_none() {
            self.load_people(cx);
        }
        cx.notify();
    }

    fn next_after(&self, step: SetupStep) -> SetupStep {
        let steps = setup_steps(self.entry);
        steps
            .iter()
            .position(|s| *s == step)
            .and_then(|at| steps.get(at + 1).copied())
            .unwrap_or(SetupStep::Done)
    }

    fn previous(&self) -> Option<SetupStep> {
        if self.step == SetupStep::Join && self.from_welcome {
            return Some(SetupStep::Welcome);
        }
        if self.step == SetupStep::Done {
            return None;
        }
        let steps = setup_steps(self.entry);
        let at = steps.iter().position(|s| *s == self.step)?;
        let prev = *steps.get(at.checked_sub(1)?)?;
        // No un-creating: never back into a created team, board or join.
        let locked = match prev {
            SetupStep::Team => self.team_id.is_some(),
            SetupStep::Board => self.board_created,
            SetupStep::Join => self.joined,
            _ => false,
        };
        (!locked).then_some(prev)
    }

    fn close(&mut self, outcome: SetupOutcome, cx: &mut gpui::Context<Self>) {
        cx.emit(SetupClosed(outcome));
    }

    // -- actions ------------------------------------------------------------

    fn on_action(&mut self, event: ActionEvent, cx: &mut gpui::Context<Self>) {
        let payload = event.payload.clone().unwrap_or(Value::Null);
        let text = payload["value"].as_str().unwrap_or_default().to_string();
        let id = event.context["id"].as_str().unwrap_or_default().to_string();
        match event.name.as_str() {
            "create" => {
                self.entry = SetupEntry::First;
                self.go(SetupStep::Team, cx);
            }
            "join" => {
                self.entry = SetupEntry::Join;
                self.from_welcome = true;
                self.go(SetupStep::Join, cx);
            }
            "name" => self.name = text,
            "token" => {
                self.token = text;
                self.preview = JoinPreview::None;
            }
            "copyFrom" => self.copy_from = payload["checked"].as_bool().unwrap_or(self.copy_from),
            "upload" => self.pick_image(cx),
            "removeImage" => self.image = None,
            "chips" => {
                let values: Vec<String> = payload["values"]
                    .as_array()
                    .map(|v| v.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default();
                self.chips = parse_invite_emails(&values.join(","), &[]);
                self.chip_errors.retain(|email, _| self.chips.contains(email));
            }
            "person" => {
                if payload["checked"].as_bool() == Some(true) {
                    self.ticked_people.insert(id);
                } else {
                    self.ticked_people.remove(&id);
                }
            }
            "copyLink" => self.copy_link(cx),
            "device" => {
                let mut ticked = self.device_rows(cx).into_iter().filter(|r| r.checked).map(|r| r.device_id).collect::<Vec<_>>();
                ticked.retain(|d| *d != id);
                if payload["checked"].as_bool() == Some(true) {
                    ticked.push(id);
                }
                self.ticked_devices = Some(ticked);
            }
            "back" => {
                if let Some(prev) = self.previous() {
                    if prev == SetupStep::Welcome {
                        self.entry = SetupEntry::First;
                        self.from_welcome = false;
                    }
                    self.go(prev, cx);
                }
            }
            "skip" => {
                let next = self.next_after(self.step);
                self.go(next, cx);
            }
            "close" => {
                let outcome = match &self.team_id {
                    Some(team_id) => SetupOutcome::Open { team_id: Some(team_id.clone()) },
                    None => SetupOutcome::Cancelled,
                };
                self.close(outcome, cx);
            }
            "next" => self.advance(cx),
            "open" => self.close(SetupOutcome::Open { team_id: self.team_id.clone() }, cx),
            _ => return,
        }
        cx.notify();
    }

    /// The primary of the current step.
    fn advance(&mut self, cx: &mut gpui::Context<Self>) {
        if self.busy {
            return;
        }
        match self.step {
            SetupStep::Team => self.create_team(cx),
            SetupStep::People => self.send_invites(cx),
            SetupStep::Devices => self.share_devices(cx),
            SetupStep::Join => match self.preview {
                JoinPreview::Ready(_) => self.accept(cx),
                _ => self.preview(cx),
            },
            SetupStep::Done => self.close(SetupOutcome::Open { team_id: self.team_id.clone() }, cx),
            // The board form submits itself (it needs its window).
            SetupStep::Board => {
                let (Some((_, form)), window) = (self.board_form.clone(), self.window) else { return };
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| form.update(cx, |form, cx| form.submit(window, cx)));
                });
            }
            SetupStep::Welcome => {}
        }
    }

    // -- team ---------------------------------------------------------------

    fn copy_from_offered(&self, cx: &App) -> Option<(String, String)> {
        let (id, name) = self.source_team.clone()?;
        let collections = Store::global(cx).collections();
        let linked = collections
            .repositories_in_team(&id, cx)
            .into_iter()
            .filter(|r| r.provider.as_deref() == Some("github"))
            .count();
        let shared = self.own_devices(cx).iter().filter(|d| d.shared_team_ids.iter().any(|t| *t == id)).count();
        offers_copy_from(linked, shared).then_some((id, name))
    }

    fn pick_image(&mut self, cx: &mut gpui::Context<Self>) {
        let receiver = crate::file_picker::prompt_for_paths(cx, gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(domain::team_image::TEAM_IMAGE.copy.upload.clone().into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let picked = cx.background_executor().spawn(async move { pick_team_image(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                match picked {
                    Ok(image) => this.image = Some(image),
                    Err(err) => crate::action_error::failed_action(
                        "upload",
                        "the team image",
                        crate::action_error::description_of(&err.to_string()),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn create_team(&mut self, cx: &mut gpui::Context<Self>) {
        let name = self.name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            crate::action_error::failed_action("create", "the team", Some("Not signed in.".into()), cx);
            return;
        };
        let copy_from = if self.entry == SetupEntry::NewTeam && self.copy_from {
            self.copy_from_offered(cx).map(|(id, _)| id)
        } else {
            None
        };
        let image = self.image.clone();
        let transport = queries::http_attachment_transport(cx);
        self.busy = true;
        cx.notify();
        let submitted = name.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::teams::teams_create_from(&trpc, &name, copy_from.as_deref()) })
                .await;
            let output = match result {
                Ok(output) => output,
                Err(err) => {
                    let _ = this.update(cx, |this, cx| {
                        crate::action_error::failed_action_err("create", "the team", &err, cx);
                        this.busy = false;
                        cx.notify();
                    });
                    return;
                }
            };
            let team_id = output.team.id.clone();
            let team_name = output.team.name.clone().unwrap_or(submitted);
            let seeded = domain::rows::Team::seeded(team_id.clone(), team_name.clone(), output.team.slug.clone());
            let _ = this.update(cx, |this, cx| {
                let store = Store::global(cx).clone();
                store.collections().seed_team(seeded, cx);
                store.resync_active(cx);
                this.team_id = Some(team_id.clone());
                this.team_name = team_name.clone();
                this.result.team = team_name.clone();
                crate::navigation::remember_team(cx, team_id.clone());
                let next = this.next_after(SetupStep::Team);
                this.go(next, cx);
            });
            // The image goes up right AFTER the create (the upload path is
            // owner-only); a failure is the failed-action toast and the flow
            // continues.
            if let (Some(image), Some(transport)) = (image, transport) {
                let upload_team = team_id.clone();
                let uploaded = cx
                    .background_executor()
                    .spawn(async move {
                        transport.upload_team_image(&upload_team, &image.filename, &image.content_type, &image.bytes)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| match uploaded {
                    // The done step's mark shows it before the row syncs.
                    Ok(icon_url) => {
                        this.uploaded_icon = Some(icon_url);
                        cx.notify();
                    }
                    Err(err) => crate::action_error::failed_action(
                        "upload",
                        "the team image",
                        crate::action_error::description_of(&err.to_string()),
                        cx,
                    ),
                });
            }
        })
        .detach();
    }

    // -- board --------------------------------------------------------------

    fn board_form(&mut self, team_id: &str, window: &mut Window, cx: &mut gpui::Context<Self>) -> Entity<CreateBoardDialogView> {
        if self.board_form.as_ref().is_some_and(|(id, _)| id != team_id) {
            self.board_form = None;
        }
        if self.board_form.is_none() {
            let (team_name, offer_linked) = (self.team_name.clone(), self.entry == SetupEntry::NewTeam);
            let view = cx.new(|cx| CreateBoardDialogView::for_setup(team_id.to_string(), &team_name, offer_linked, window, cx));
            // The footer's Create board follows the form.
            self._subscriptions.push(cx.observe(&view, |_, _, cx| cx.notify()));
            self._subscriptions.push(cx.subscribe(&view, move |this: &mut Self, _, created: &BoardCreated, cx| {
                this.board_created = true;
                this.result.board = Some((created.prefix.clone(), created.repository.clone()));
                let next = this.next_after(SetupStep::Board);
                this.go(next, cx);
            }));
            self.board_form = Some((team_id.to_string(), view));
        }
        self.board_form.clone().expect("created above").1
    }

    // -- people -------------------------------------------------------------

    fn load_people(&mut self, cx: &mut gpui::Context<Self>) {
        let (Some(trpc), Some(team_id)) = (queries::trpc_client(cx), self.team_id.clone()) else { return };
        self.people = Some(Vec::new());
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { api::teams::teams_setup_people(&trpc, &team_id) }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(mut people) => {
                        people.truncate(spec::max_suggestions());
                        this.people = Some(people);
                    }
                    Err(err) => log::warn!("[ui] teams.setupPeople failed: {err}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Emails + ticked people, in order, each once.
    fn invitees(&self) -> Vec<String> {
        let mut out = self.chips.clone();
        for person in self.people.iter().flatten() {
            let email = person.email.to_lowercase();
            if self.ticked_people.contains(&person.user_id) && !out.contains(&email) {
                out.push(email);
            }
        }
        out
    }

    fn send_invites(&mut self, cx: &mut gpui::Context<Self>) {
        let invitees = self.invitees();
        if invitees.is_empty() {
            let next = self.next_after(SetupStep::People);
            self.go(next, cx);
            return;
        }
        let (Some(trpc), Some(team_id)) = (queries::trpc_client(cx), self.team_id.clone()) else { return };
        self.busy = true;
        self.chip_errors.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    invitees
                        .into_iter()
                        .map(|email| {
                            let sent = api::teams::team_invites_create(
                                &trpc,
                                &team_id,
                                api::teams::TeamRole::Member,
                                Some(&email),
                                api::teams::InviteExtras::default(),
                            );
                            (email, sent.map(|_| ()).map_err(|err| err.to_string()))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                let mut failed = ChipErrors::new();
                for (email, sent) in results {
                    match sent {
                        Ok(()) => {
                            this.result.invites += 1;
                            this.chips.retain(|chip| *chip != email);
                            if let Some(person) = this.people.iter().flatten().find(|p| p.email.to_lowercase() == email) {
                                let user_id = person.user_id.clone();
                                this.ticked_people.remove(&user_id);
                                this.people.iter_mut().for_each(|people| people.retain(|p| p.user_id != user_id));
                            }
                        }
                        Err(message) => {
                            if !this.chips.contains(&email) {
                                this.chips.push(email.clone());
                            }
                            failed.insert(email, message);
                        }
                    }
                }
                // A failure keeps that chip with the error; the rest went.
                if failed.is_empty() {
                    let next = this.next_after(SetupStep::People);
                    this.go(next, cx);
                } else {
                    this.chip_errors = failed;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_link(&mut self, cx: &mut gpui::Context<Self>) {
        if let Some(url) = self.invite_url.clone() {
            cx.write_to_clipboard(ClipboardItem::new_string(url));
            self.copied = true;
            return;
        }
        let (Some(trpc), Some(team_id), Some(account)) = (queries::trpc_client(cx), self.team_id.clone(), queries::active_account(cx)) else { return };
        let base = account.instance_url;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api::teams::team_invites_create(&trpc, &team_id, api::teams::TeamRole::Member, None, api::teams::InviteExtras::default())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(out) => {
                        let url = format!("{base}/invite/{}", out.token);
                        cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                        this.invite_url = Some(url);
                        this.copied = true;
                    }
                    Err(err) => crate::action_error::failed_action_err("create", "the invite link", &err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -- devices ------------------------------------------------------------

    fn own_devices(&self, cx: &App) -> Vec<domain::rows::DeviceRow> {
        let Some(me) = queries::active_account(cx).map(|a| a.user_id) else { return Vec::new() };
        Store::global(cx)
            .collections()
            .devices
            .read(cx)
            .iter()
            .filter(|d| d.user_id.as_deref() == Some(me.as_str()) && !d.is_space())
            .cloned()
            .collect()
    }

    fn setup_devices(&self, cx: &App) -> Vec<SetupDevice> {
        let now_ms = chrono::Utc::now().timestamp_millis();
        self.own_devices(cx)
            .into_iter()
            .map(|d| SetupDevice {
                device_id: d.device_id.clone().unwrap_or_else(|| d.id.clone()),
                label: d.label.clone().unwrap_or_default(),
                kind: d.kind.clone().unwrap_or_default(),
                platform: d.platform.clone(),
                online: crate::device_settings::device_is_online(&d, now_ms),
                // `sandbox_decided_at` is server-only: a device already
                // shared somewhere, or sandboxed, has been decided.
                sandbox_decided: !d.shared_team_ids.is_empty() || d.sandbox,
                sandbox_ready: sandbox_doctor_state(d.doctor.as_ref()).as_deref() == Some("ok"),
                sandbox: d.sandbox,
                shared_team_ids: d.shared_team_ids,
            })
            .collect()
    }

    fn device_rows(&self, cx: &App) -> Vec<spec::SetupDeviceRow> {
        let team_id = self.team_id.clone().unwrap_or_default();
        let source = if self.entry == SetupEntry::NewTeam && self.copy_from { self.source_team.as_ref().map(|(id, _)| id.as_str()) } else { None };
        device_rows(&team_id, source, &self.setup_devices(cx), self.ticked_devices.as_deref())
    }

    /// The rows whose switch differs from the synced share (`(device, share)`).
    fn device_changes(&self, cx: &App) -> Vec<(String, bool)> {
        let team_id = self.team_id.clone().unwrap_or_default();
        let devices = self.setup_devices(cx);
        self.device_rows(cx)
            .into_iter()
            .filter_map(|row| {
                let shared = devices.iter().find(|d| d.device_id == row.device_id)?.shared_team_ids.iter().any(|t| *t == team_id);
                (shared != row.checked).then_some((row.device_id, row.checked))
            })
            .collect()
    }

    fn share_devices(&mut self, cx: &mut gpui::Context<Self>) {
        let rows = self.device_rows(cx);
        self.result.devices = rows.iter().filter(|r| r.checked).map(|r| (r.label.clone(), r.badge)).collect();
        let changes = self.device_changes(cx);
        let next = self.next_after(SetupStep::Devices);
        let (Some(trpc), Some(team_id)) = (queries::trpc_client(cx), self.team_id.clone()) else {
            self.go(next, cx);
            return;
        };
        if changes.is_empty() {
            self.go(next, cx);
            return;
        }
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let failed = cx
                .background_executor()
                .spawn(async move {
                    changes
                        .into_iter()
                        .filter_map(|(device, shared)| api::devices::set_shared(&trpc, &device, &team_id, shared).err())
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if let Some(err) = failed.first() {
                    crate::action_error::failed_action_err("share", "the device", err, cx);
                } else {
                    this.go(next, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -- join ---------------------------------------------------------------

    fn preview(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(token) = crate::join_team::extract_token(&self.token) else { return };
        let Some(trpc) = queries::trpc_client(cx) else { return };
        self.preview = JoinPreview::Loading;
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { api::teams::team_invites_get_by_token(&trpc, &token) }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.preview = match result {
                    Ok(invite) => {
                        let team = invite.team_name.clone().unwrap_or_default();
                        if invite.accepted_at.is_some() {
                            JoinPreview::Used(team)
                        } else if crate::join_team::invite_expired(&invite, chrono::Utc::now()) {
                            JoinPreview::Expired(team)
                        } else {
                            JoinPreview::Ready(invite)
                        }
                    }
                    Err(err) => {
                        crate::action_error::failed_action_err("load", "the invite", &err, cx);
                        JoinPreview::None
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn accept(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(token) = crate::join_team::extract_token(&self.token) else { return };
        let Some(trpc) = queries::trpc_client(cx) else { return };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { api::teams::team_invites_accept(&trpc, &token) }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(output) => {
                        if let Some(team) = output.team {
                            let name = team.name.clone().unwrap_or_default();
                            let store = Store::global(cx).clone();
                            store.collections().seed_team(domain::rows::Team::seeded(team.id.clone(), name.clone(), team.slug.clone()), cx);
                            store.resync_active(cx);
                            crate::navigation::remember_team(cx, team.id.clone());
                            this.team_id = Some(team.id);
                            if !name.is_empty() {
                                this.team_name = name.clone();
                                this.result.team = name;
                            }
                        }
                        crate::onboarding::stamp_local_onboarding(cx);
                        this.joined = true;
                        let next = this.next_after(SetupStep::Join);
                        this.go(next, cx);
                    }
                    Err(err) => crate::action_error::failed_action_err("accept", "the invite", &err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -- projection ---------------------------------------------------------

    fn team_icon(&self, cx: &App) -> Option<String> {
        let team_id = self.team_id.as_deref()?;
        let synced = Store::global(cx).collections().teams.read(cx).get(team_id).and_then(|team| team.icon_url.clone());
        synced.or_else(|| self.uploaded_icon.clone())
    }

    fn shape(&self, cx: &mut App) -> Shape {
        let mut shape = Shape { entry: self.entry, step: self.step, ..Shape::default() };
        shape.can_back = self.previous().is_some();
        match self.step {
            SetupStep::Team => shape.copy_from = self.entry == SetupEntry::NewTeam && self.copy_from_offered(cx).is_some(),
            SetupStep::People => {
                let nav = spec::people_nav(self.invitees().len(), self.copied);
                (shape.skip, shape.primary) = (nav.skip, nav.primary.is_some());
                shape.people = if self.entry == SetupEntry::NewTeam {
                    self.people.iter().flatten().map(|p| (p.user_id.clone(), p.name.clone(), p.image.clone(), p.teams.join(", "))).collect()
                } else {
                    Vec::new()
                };
            }
            SetupStep::Devices => {
                shape.devices = self.device_rows(cx).into_iter().map(|r| (r.device_id, r.label)).collect();
            }
            SetupStep::Done => {
                shape.done = done_rows(self.entry, &self.result).into_iter().map(|r| (r.title, r.subtitle)).collect();
                if let Some(team_id) = &self.team_id {
                    let progress = crate::getting_started::GettingStartedProgress::global(cx);
                    let snapshot = progress.read(cx).snapshot(team_id, cx);
                    shape.next = snapshot
                        .model
                        .entries
                        .iter()
                        .filter(|e| !e.done)
                        .take(3)
                        .map(|e| {
                            let step = crate::getting_started::step(e.key);
                            (step.title.to_string(), step.icon.to_string())
                        })
                        .collect();
                }
            }
            SetupStep::Join => {
                shape.join = match &self.preview {
                    JoinPreview::Ready(invite) => JoinShape::Ready(
                        invite.members.iter().map(|m| (m.name.clone().unwrap_or_default(), m.image.clone())).collect(),
                    ),
                    JoinPreview::Expired(_) => JoinShape::Refused(copy("join.expired")),
                    JoinPreview::Used(_) => JoinShape::Refused(copy("join.used")),
                    JoinPreview::None | JoinPreview::Loading => JoinShape::Link,
                };
            }
            SetupStep::Welcome | SetupStep::Board => {}
        }
        shape
    }

    /// The data the documents bind (`/s`).
    fn data(&self, cx: &App) -> Value {
        let team = self.team_name.as_str();
        let (title, subtitle) = match self.step {
            SetupStep::Welcome => (copy("welcome.title").to_string(), String::new()),
            SetupStep::Team if self.entry == SetupEntry::NewTeam => (copy("team.newTitle").to_string(), String::new()),
            SetupStep::Team => (copy("team.title").to_string(), String::new()),
            SetupStep::Board => (copy("board.title").to_string(), String::new()),
            SetupStep::People => (copy("people.title").to_string(), String::new()),
            SetupStep::Devices if self.entry == SetupEntry::NewTeam => (copy_with("devices.shareTitle", &[("team", team)]), String::new()),
            SetupStep::Devices => (copy("devices.title").to_string(), String::new()),
            SetupStep::Done => (copy_with("done.title", &[("team", team)]), String::new()),
            SetupStep::Join => match &self.preview {
                JoinPreview::Ready(invite) => {
                    let team = invite.team_name.clone().unwrap_or_default();
                    let by = invite.inviter_name.clone().map(|n| copy_with("join.invitedBy", &[("inviter", &n)])).unwrap_or_default();
                    (copy_with("join.title", &[("team", &team)]), by)
                }
                JoinPreview::Expired(team) | JoinPreview::Used(team) if !team.is_empty() => (copy_with("join.title", &[("team", team)]), String::new()),
                _ => (copy("welcome.join").to_string(), String::new()),
            },
        };
        let count = match self.step {
            SetupStep::People => self.invitees().len(),
            SetupStep::Devices => self.device_changes(cx).iter().filter(|(_, share)| *share).count(),
            _ => 0,
        };
        let primary = match self.step {
            SetupStep::Join => match &self.preview {
                JoinPreview::Ready(invite) => copy_with("join.accept", &[("team", invite.team_name.as_deref().unwrap_or_default())]),
                _ => copy("continue").to_string(),
            },
            SetupStep::Done => copy_with("done.open", &[("team", team)]),
            step => primary_label(step, count),
        };
        let primary_disabled = self.busy
            || match self.step {
                SetupStep::Team => self.name.trim().is_empty(),
                SetupStep::Join => crate::join_team::extract_token(&self.token).is_none(),
                SetupStep::Board => self.board_form.as_ref().is_none_or(|(_, form)| !form.read(cx).can_submit(cx)),
                _ => false,
            };
        let busy = self.busy
            || self.step == SetupStep::Board && self.board_form.as_ref().is_some_and(|(_, form)| form.read(cx).is_submitting());
        let stepper = stepper_steps(self.entry);
        let step_index = stepper.iter().position(|s| *s == self.step).unwrap_or(0);
        // The slug preview shows the origin without its scheme ×4.
        let origin = queries::active_account(cx).map(|a| a.instance_url).unwrap_or_default();
        let origin = origin.split_once("://").map_or(origin.as_str(), |(_, host)| host).trim_end_matches('/');
        let rows = if self.step == SetupStep::Devices { self.device_rows(cx) } else { Vec::new() };
        let own = if rows.is_empty() { Vec::new() } else { self.setup_devices(cx) };
        // #EXP-2369 (`devicePresence`): a cloud device that is not running
        // reads its state badge's label, never Online / Offline.
        let cloud: Vec<(String, String)> = if rows.is_empty() {
            Vec::new()
        } else {
            self.own_devices(cx)
                .iter()
                .filter_map(|d| Some((d.device_id.clone().unwrap_or_else(|| d.id.clone()), crate::cloud_device::presence(d, false, cx).badge?.label)))
                .collect()
        };
        // #EXP-2873 (devices-list.json `signedOut`): these are the person's own.
        let signed_out: Vec<String> = self.own_devices(cx).into_iter().filter(|d| d.is_signed_out()).map(|d| d.device_id.unwrap_or(d.id)).collect();
        let ended = |id: &str| domain::devices_list::signed_out_line(signed_out.iter().any(|device| device == id), true);
        let status = |id: &str| {
            let badge = ended(id).or_else(|| cloud.iter().find(|(device, _)| device == id).map(|(_, label)| label.as_str()));
            own.iter().find(|d| d.device_id == id).map(|d| device_status(d, badge)).unwrap_or_default()
        };
        let devices: Vec<Value> = rows
            .iter()
            .map(|r| json!({"status": status(&r.device_id), "signedIn": ended(&r.device_id).is_none(), "signedOut": ended(&r.device_id).is_some(), "checked": r.checked, "shield": r.badge.is_some_and(|b| !b.warning()), "warning": r.badge.is_some_and(SandboxBadge::warning), "badge": r.badge.map(SandboxBadge::label).unwrap_or_default()}))
            .collect();
        let people: Vec<Value> = self
            .people
            .iter()
            .flatten()
            .map(|p| json!({"checked": self.ticked_people.contains(&p.user_id)}))
            .collect();
        let chip_error = self.chip_errors.iter().map(|(email, message)| format!("{email}: {message}")).collect::<Vec<_>>().join("\n");
        let copy_from_label = self.source_team.as_ref().map(|(_, name)| copy_with("team.copyFrom", &[("team", name)])).unwrap_or_default();
        let mark = match &self.preview {
            JoinPreview::Ready(invite) if self.step == SetupStep::Join => invite.team_icon_url.clone(),
            _ => self.team_icon(cx),
        }
        .filter(|src| !src.trim().is_empty());
        json!({
            "title": title,
            "subtitle": subtitle,
            "hasSubtitle": !subtitle.is_empty(),
            "stepIndex": step_index,
            "canBack": self.previous().is_some(),
            "primary": primary,
            "primaryDisabled": primary_disabled && !busy,
            "busy": busy,
            "name": self.name,
            "slug": format!("{origin}/t/{}", slug_preview(&self.name)),
            "hasImage": self.image.is_some(),
            "noImage": self.image.is_none(),
            "imageSrc": self.image.as_ref().map(|image| image.preview.clone()).unwrap_or_default(),
            "copyFrom": self.copy_from,
            "copyFromLabel": copy_from_label,
            "chips": self.chips,
            "hasChipError": !chip_error.is_empty(),
            "chipError": chip_error,
            "people": people,
            "linkLabel": if self.copied { copy("people.copied") } else { copy("people.copy") },
            "link": self.invite_url.clone().unwrap_or_default(),
            "devices": devices,
            "anyTicked": rows.iter().any(|r| r.checked),
            "hasMark": mark.is_some(),
            "noMark": mark.is_none(),
            "markSrc": mark.unwrap_or_default(),
            "token": self.token,
        })
    }
}

/// What the documents' STRUCTURE depends on (rows, branches); everything
/// else is bound data, so typing never rebuilds a tree.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shape {
    entry: SetupEntry,
    step: SetupStep,
    can_back: bool,
    /// The people step's `people_nav` (true elsewhere).
    skip: bool,
    primary: bool,
    copy_from: bool,
    /// `(user id, name, image, teams)`.
    people: Vec<(String, String, Option<String>, String)>,
    /// `(device id, label)`.
    devices: Vec<(String, String)>,
    done: Vec<(String, Option<String>)>,
    /// Getting started: `(title, icon concept)`.
    next: Vec<(String, String)>,
    join: JoinShape,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum JoinShape {
    #[default]
    Link,
    /// The members' `(name, image)`.
    Ready(Vec<(String, Option<String>)>),
    Refused(&'static str),
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            entry: SetupEntry::First,
            step: SetupStep::Welcome,
            can_back: false,
            skip: true,
            primary: true,
            copy_from: false,
            people: Vec::new(),
            devices: Vec::new(),
            done: Vec::new(),
            next: Vec::new(),
            join: JoinShape::Link,
        }
    }
}

impl Shape {
    /// The steps under the team's mark: done and the invite preview.
    fn shows_mark(&self) -> bool {
        match self.step {
            SetupStep::Done => true,
            SetupStep::Join => matches!(self.join, JoinShape::Ready(_)),
            _ => false,
        }
    }
}

/// The welcome's brand mark (web `BrandHeading`).
const BRAND_MARK_PX: u32 = 56;
/// The catalog's `xl` Icon (`$control.iconXl`).
const ICON_XL_PX: f32 = 24.;

/// A device row's muted line ×4: `Linux server · Online`. `badge` = a cloud
/// device's state badge label (#EXP-2369), in place of Online / Offline (#EXP-2873: or the signed-out line).
fn device_status(device: &SetupDevice, badge: Option<&str>) -> String {
    let platform = match device.platform.as_deref() {
        Some("macos") => "macOS",
        Some("windows") => "Windows",
        Some("linux") => "Linux",
        _ => "",
    };
    let kind = if device.kind == "server" { format!("{platform} server") } else { platform.to_string() };
    let state = badge.unwrap_or(if device.online { "Online" } else { "Offline" });
    [kind.trim(), state].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn path(p: &str) -> Value {
    json!({"@path": format!("/s/{p}")})
}

fn event(name: &str) -> Value {
    json!({"event": {"name": name}})
}

fn event_with(name: &str, id: &str) -> Value {
    json!({"event": {"name": name, "context": {"id": id}}})
}

fn text(id: &str, value: Value, variant: &str) -> Value {
    json!({"id": id, "component": "Text", "props": {"text": value, "variant": variant}})
}

fn stack(id: &str, gap: &str, children: Vec<Value>) -> Value {
    json!({"id": id, "component": "Stack", "props": {"direction": "vertical", "gap": gap, "align": "stretch"}, "children": children})
}

/// team-image.json's mark at `teamImage.markSize`: the bound image, else the
/// group glyph.
fn team_mark(id: &str, src: &str, has: &str, none: &str) -> Value {
    let (side, mark) = (spec::team_image_mark_size(), &domain::team_image::TEAM_IMAGE.mark);
    json!({"id": id, "component": "Box", "style": {"display": "flex", "alignItems": "center", "justifyContent": "center", "flexShrink": 0, "width": side, "height": side, "overflow": "hidden"}, "children": [
        {"id": format!("{id}_picture"), "component": "Image", "visible": path(has), "props": {"src": path(src), "alt": "", "fit": "cover", "fallback": mark.glyph},
            "style": {"width": side, "height": side, "borderRadius": side * mark.radius_fraction}},
        {"id": format!("{id}_glyph"), "component": "Icon", "visible": path(none), "props": {"name": mark.glyph, "size": "xl"}, "style": {"width": side, "height": side}}
    ]})
}

/// The head: newTeam's close, the Stepper (stepper steps only), the title
/// and the muted subtitle.
pub(crate) fn head_tree(shape: &Shape) -> Value {
    let stepper = stepper_steps(shape.entry);
    let mut row = Vec::new();
    if stepper.contains(&shape.step) {
        let steps: Vec<Value> = stepper.iter().map(|s| json!({"label": s.label()})).collect();
        row.push(json!({"id": "stepper_slot", "component": "Box", "style": {"flexGrow": 1, "flexBasis": 0, "minWidth": 0}, "children": [
            {"id": test_id("stepper"), "component": "Stepper", "props": {"steps": steps, "current": path("stepIndex"), "orientation": "horizontal"}}
        ]}));
    }
    if shape.entry == SetupEntry::NewTeam {
        row.push(json!({"id": test_id("close"), "component": "Button", "props": {"icon": "ui-close", "variant": "ghost", "size": "icon"}, "@accessibility": {"label": copy("close")}, "on": {"press": event("close")}}));
    }
    let mut children = Vec::new();
    if !row.is_empty() {
        children.push(json!({"id": "head_row", "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center", "justify": "end"}, "children": row}));
    }
    stack("head", "md", children)
}

/// The step's title and muted line: in the card, centred under the mark on
/// the welcome, the invite preview and done.
pub(crate) fn title_tree(shape: &Shape) -> Value {
    let mut children = Vec::new();
    let welcome = shape.step == SetupStep::Welcome;
    if welcome {
        children.push(json!({"id": "brand_row", "component": "Stack", "props": {"direction": "horizontal", "justify": "center"}, "children": [{"id": "brand", "component": "Icon", "props": {"name": "brand-exponential", "size": "xl"}, "style": {"width": BRAND_MARK_PX, "height": BRAND_MARK_PX}}]}));
    }
    // team-image.json: the team's mark over done and the invite preview.
    let centred = shape.shows_mark();
    if centred {
        children.push(json!({"id": "mark_row", "component": "Stack", "props": {"direction": "horizontal", "justify": "center"}, "children": [team_mark("team_mark", "markSrc", "hasMark", "noMark")]}));
    }
    let level = if centred || welcome { "h2" } else { "h3" };
    let mut title = json!({"id": "title", "component": "Heading", "props": {"text": path("title"), "level": level}});
    let mut subtitle = text("subtitle", path("subtitle"), "muted");
    if centred || welcome {
        title["style"] = json!({"textAlign": "center"});
        subtitle["style"] = json!({"textAlign": "center"});
    }
    children.push(title);
    subtitle["visible"] = path("hasSubtitle");
    children.push(subtitle);
    stack("title_block", "sm", children)
}

/// The footer: Back (ghost, leading), Skip (ghost; the filled secondary
/// where it stands alone, #EXP-2973) and the primary.
fn footer(shape: &Shape, primary: bool) -> Value {
    let mut trailing = Vec::new();
    let primary = primary && shape.primary;
    if shape.step.skippable() && shape.skip {
        trailing.push(json!({"id": test_id("skip"), "component": "Button", "props": {"label": copy("skip"), "variant": if primary { "ghost" } else { "secondary" }}, "on": {"press": event("skip")}}));
    }
    if primary {
        trailing.push(json!({"id": test_id("advance"), "component": "Button", "props": {"label": path("primary"), "disabled": path("primaryDisabled"), "loading": path("busy")}, "on": {"press": event("next")}}));
    }
    let mut row = vec![];
    if shape.can_back {
        row.push(json!({"id": test_id("back"), "component": "Button", "props": {"label": copy("back"), "icon": "ui-back", "variant": "ghost"}, "on": {"press": event("back")}}));
    }
    row.push(json!({"id": "footer_spacer", "component": "Box", "style": {"flexGrow": 1}}));
    row.extend(trailing);
    json!({"id": "footer", "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"}, "children": row})
}

/// The step's own document under the head (and under the native block on
/// the board and devices steps).
pub(crate) fn body_tree(shape: &Shape) -> Value {
    let mut children: Vec<Value> = Vec::new();
    match shape.step {
        SetupStep::Welcome => {
            let mut rows: Vec<Value> = Vec::new();
            for (id, title, hint, icon) in [
                ("create", copy("welcome.create"), copy("welcome.createHint"), "ui-add"),
                ("join", copy("welcome.join"), copy("welcome.joinHint"), "link"),
            ] {
                rows.push(json!({"id": format!("welcome_{id}"), "component": "Row", "props": {"title": title, "subtitle": hint, "icon": icon, "chevron": "right", "pressable": true}, "on": {"press": event(id)}}));
            }
            // Flat rows, hairline-divided (a Section without a title).
            children.push(json!({"id": "welcome_rows", "component": "Section", "children": rows}));
        }
        SetupStep::Team => {
            let name = json!({"id": "team_name", "component": "Input", "props": {"label": copy("team.name"), "name": "teamName", "placeholder": copy("team.namePlaceholder"), "value": path("name")},
                "on": {"change": event("name"), "submit": event("next")}});
            children.push(stack("team_name_block", "xs", vec![name, text("team_slug", path("slug"), "muted")]));
            // team-image.json's row: the mark (the picked image, else the
            // group glyph), Upload, then Remove once picked.
            let mark = team_mark("team_image_mark", "imageSrc", "hasImage", "noImage");
            children.push(json!({"id": "team_image", "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"}, "children": [
                {"id": "team_image_label", "component": "Text", "props": {"text": copy("team.image"), "variant": "label"}, "style": {"flexGrow": 1}},
                mark,
                {"id": "team_image_upload", "component": "Button", "props": {"label": domain::team_image::TEAM_IMAGE.copy.upload, "variant": "outline", "size": "sm"}, "on": {"press": event("upload")}},
                {"id": "team_image_remove", "component": "Button", "visible": path("hasImage"), "props": {"icon": "ui-delete", "variant": "ghost", "size": "icon"}, "@accessibility": {"label": domain::team_image::TEAM_IMAGE.copy.remove}, "on": {"press": event("removeImage")}}
            ]}));
            if shape.copy_from {
                children.push(json!({"id": "team_copy_from", "component": "Switch", "props": {"label": path("copyFromLabel"), "name": "copyFrom", "checked": path("copyFrom"), "description": copy("team.copyFromHint")}, "on": {"change": event("copyFrom")}}));
            }
        }
        // The native board form sits above; Create board is the footer's.
        SetupStep::Board => {}
        SetupStep::People => {
            children.push(json!({"id": "people_emails", "component": "ChipInput", "props": {"label": copy("people.emails"), "name": "emails", "values": path("chips"), "placeholder": copy("people.emailsPlaceholder")}, "on": {"change": event("chips")}}));
            let mut error = text("people_error", path("chipError"), "caption");
            error["visible"] = path("hasChipError");
            error["props"]["tone"] = json!("danger");
            children.push(error);
            if !shape.people.is_empty() {
                let rows: Vec<Value> = shape
                    .people
                    .iter()
                    .enumerate()
                    .map(|(i, (user_id, name, image, teams))| {
                        json!({"id": format!("person_{i}"), "component": "Row", "props": {"title": name, "subtitle": teams},
                            "slots": {
                                "leading": {"id": format!("person_{i}_avatar"), "component": "Avatar", "props": {"name": name, "src": image.clone().unwrap_or_default(), "seed": user_id, "size": "sm"}},
                                "trailing": {"id": format!("person_{i}_check"), "component": "Checkbox", "props": {"label": "", "name": format!("person_{i}"), "checked": path(&format!("people/{i}/checked"))}, "style": {"gap": 0}, "on": {"change": event_with("person", user_id)}}
                            }})
                    })
                    .collect();
                children.push(json!({"id": "people_suggestions", "component": "Section", "props": {"title": copy("people.suggestions"), "count": rows.len()}, "children": rows}));
            }
            children.push(json!({"id": "people_rule", "component": "Separator"}));
            children.push(json!({"id": "people_link", "component": "Row", "props": {"title": copy("people.link"), "subtitle": path("link"), "icon": "link"},
                "slots": {"trailing": {"id": "people_link_copy", "component": "Button", "props": {"label": path("linkLabel"), "icon": "copy", "variant": "outline", "size": "sm"}, "on": {"press": event("copyLink")}}}}));
        }
        SetupStep::Devices => {
            if !shape.devices.is_empty() {
                let rows: Vec<Value> = shape
                    .devices
                    .iter()
                    .enumerate()
                    .map(|(i, (device_id, label))| {
                        // #EXP-2349: THE Row's look (glyph, title over the muted
                        // status, the switch trailing) with the sandbox badge
                        // right AFTER the name on its line: the catalog Badge,
                        // `outline`, its icon the shield or `ui-warning`,
                        // never shrinking: the name truncates first.
                        json!({"id": format!("device_{i}"), "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.sm", "minHeight": "$control.row", "paddingHorizontal": "$spacing.md"}, "children": [
                            {"id": format!("device_{i}_icon"), "component": "Icon", "props": {"name": "server", "size": "sm"}},
                            {"id": format!("device_{i}_body"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": "$spacing.xxs", "flexGrow": 1, "minWidth": 0, "paddingVertical": "$spacing.xs"}, "children": [
                                {"id": format!("device_{i}_line"), "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.sm", "minWidth": 0}, "children": [
                                    {"id": format!("device_{i}_title"), "component": "Text", "props": {"text": label, "variant": "body", "lines": 1}, "style": {"flexShrink": 1, "minWidth": 0}},
                                    // Badge's `icon` takes no binding: one node per glyph.
                                    {"id": format!("device_{i}_badge"), "component": "Badge", "visible": path(&format!("devices/{i}/shield")), "props": {"text": path(&format!("devices/{i}/badge")), "variant": "outline", "icon": "shield-check"}, "style": {"flexShrink": 0}},
                                    {"id": format!("device_{i}_badge_warning"), "component": "Badge", "visible": path(&format!("devices/{i}/warning")), "props": {"text": path(&format!("devices/{i}/badge")), "variant": "outline", "icon": "ui-warning"}, "style": {"flexShrink": 0}}
                                ]},
                                {"id": format!("device_{i}_status"), "component": "Text", "visible": path(&format!("devices/{i}/signedIn")), "props": {"text": path(&format!("devices/{i}/status")), "variant": "muted", "lines": 1}},
                                {"id": format!("device_{i}_signed_out"), "component": "Text", "visible": path(&format!("devices/{i}/signedOut")), "props": {"text": path(&format!("devices/{i}/status")), "variant": "muted", "tone": "warning", "lines": 1}}
                            ]},
                            {"id": format!("device_{i}_switch"), "component": "Switch", "props": {"label": "", "name": format!("device_{i}"), "checked": path(&format!("devices/{i}/checked"))}, "on": {"change": event_with("device", device_id)}}
                        ]})
                    })
                    .collect();
                // New team: the rows alone under the card's title.
                let mut yours = json!({"id": "devices_yours", "component": "Section", "children": rows});
                if shape.entry != SetupEntry::NewTeam {
                    yours["props"] = json!({"title": copy("devices.yours")});
                }
                children.push(yours);
                // #EXP-2502 (one card level): the sandbox notice is an inline
                // row of the step card, never a framed box (web `devices-step.tsx`).
                children.push(json!({"id": "devices_sandbox", "component": "Box", "visible": path("anyTicked"), "style": {"display": "flex", "flexDirection": "row", "alignItems": "flex-start", "gap": "$spacing.sm"}, "children": [
                    {"id": "devices_sandbox_icon", "component": "Icon", "props": {"name": "ui-info", "size": "sm", "tone": "info"}},
                    {"id": "devices_sandbox_body", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": "$spacing.xxs", "flexGrow": 1, "minWidth": 0}, "children": [
                        {"id": "devices_sandbox_title", "component": "Text", "props": {"text": copy("devices.sandboxTitle"), "variant": "label"}},
                        {"id": "devices_sandbox_message", "component": "Text", "props": {"text": copy("devices.sandboxBody"), "variant": "muted"}}
                    ]}
                ]}));
            }
        }
        SetupStep::Done => {
            if !shape.done.is_empty() {
                let rows: Vec<Value> = shape
                    .done
                    .iter()
                    .enumerate()
                    .map(|(i, (title, subtitle))| {
                        let mut row = json!({"id": format!("done_{i}"), "component": "Row", "props": {"title": title, "icon": "circle-check"}});
                        if let Some(subtitle) = subtitle {
                            row["props"]["subtitle"] = json!(subtitle);
                        }
                        row
                    })
                    .collect();
                children.push(json!({"id": "done_set_up", "component": "Section", "props": {"title": copy("done.setUp")}, "children": rows}));
            }
            if !shape.next.is_empty() {
                let rows: Vec<Value> = shape
                    .next
                    .iter()
                    .enumerate()
                    .map(|(i, (title, icon))| json!({"id": format!("next_{i}"), "component": "Row", "props": {"title": title, "icon": icon, "chevron": "right", "pressable": true}, "on": {"press": event("open")}}))
                    .collect();
                children.push(json!({"id": "done_next", "component": "Section", "props": {"title": copy("done.next")}, "children": rows}));
            }
            children.push(json!({"id": test_id("advance"), "component": "Button", "props": {"label": path("primary")}, "style": {"width": "100%"}, "on": {"press": event("open")}}));
        }
        SetupStep::Join => match &shape.join {
            JoinShape::Link => {
                children.push(json!({"id": "join_link", "component": "Input", "props": {"label": copy("join.link"), "name": "inviteLink", "placeholder": copy("join.linkPlaceholder"), "value": path("token")},
                    "on": {"change": event("token"), "submit": event("next")}}));
            }
            JoinShape::Ready(members) => {
                let people: Vec<Value> = members.iter().map(|(name, image)| json!({"name": name, "src": image.clone().unwrap_or_default()})).collect();
                if !people.is_empty() {
                    children.push(json!({"id": "join_members_row", "component": "Stack", "props": {"direction": "horizontal", "justify": "center"}, "children": [
                        {"id": "join_members", "component": "AvatarGroup", "props": {"people": people}}
                    ]}));
                }
            }
            JoinShape::Refused(message) => {
                children.push(json!({"id": "join_refused", "component": "Alert", "props": {"title": message, "type": "warning"}}));
            }
        },
    }
    stack("body", "lg", children)
}

/// The buttons under the card; nothing on the welcome and done.
pub(crate) fn foot_tree(shape: &Shape) -> Value {
    let shown = shape.step != SetupStep::Done && shape.step != SetupStep::Welcome || shape.can_back;
    let primary = !matches!(shape.step, SetupStep::Welcome | SetupStep::Done) && !(shape.step == SetupStep::Join && matches!(shape.join, JoinShape::Refused(_)));
    stack("foot", "lg", if shown { vec![footer(shape, primary)] } else { Vec::new() })
}

impl Render for TeamSetupView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "TeamSetupView").entered();
        let shape = self.shape(cx);
        let data = self.data(cx);
        let head_tree = head_tree(&shape);
        let has_head = head_tree["children"].as_array().is_some_and(|c| !c.is_empty());
        crate::ci_run::show(&self.head, &mut self.head_last, head_tree, cx);
        crate::ci_run::show(&self.title, &mut self.title_last, title_tree(&shape), cx);
        let body_tree = body_tree(&shape);
        let has_body = body_tree["children"].as_array().is_some_and(|c| !c.is_empty());
        let foot_tree = foot_tree(&shape);
        let has_foot = foot_tree["children"].as_array().is_some_and(|c| !c.is_empty());
        crate::ci_run::show(&self.body, &mut self.body_last, body_tree, cx);
        crate::ci_run::show(&self.foot, &mut self.foot_last, foot_tree, cx);
        if data != self.data_last {
            crate::ci_run::set_data(&self.head, "/s", data.clone(), cx);
            for surface in [&self.title, &self.body, &self.foot] {
                crate::ci_run::set_data(surface, "/s", data.clone(), cx);
            }
            self.data_last = data;
        }
        // The native block between the head and the step's document.
        let native: Option<gpui::AnyElement> = match self.step {
            SetupStep::Board => self.team_id.clone().map(|team_id| self.board_form(&team_id, window, cx).into_any_element()),
            SetupStep::Devices => {
                // New team: the person's devices alone (their device is set up).
                let doctor = (self.entry != SetupEntry::NewTeam).then(|| self.doctor.get_or_insert_with(|| cx.new(|cx| DoctorPanel::new(window, cx).without_recheck())).clone());
                let has_server = self.own_devices(cx).iter().any(|d| d.kind.as_deref() == Some("server"));
                let card = (!has_server).then(|| {
                    self.server_card.get_or_insert_with(|| cx.new(|cx| crate::device_setup::ServerCard::new(window, cx))).clone()
                });
                // #EXP-2369: the cloud card FIRST among the block's cards
                // (with an active plan or a live cloud device).
                // #EXP-2372: the run's team is the starter team; the first
                // prompt ends the run (onboarding stamped) before the
                // composer opens.
                let team_id = self.team_id.clone();
                let cloud = crate::cloud_device::live_card_shows(team_id.as_deref(), cx).then(|| {
                    let wizard = cx.entity().downgrade();
                    self.cloud_card
                        .get_or_insert_with(|| {
                            cx.new(|_| {
                                crate::cloud_device::CloudCard::live("team-setup-cloud", team_id).before_first_prompt(std::rc::Rc::new(move |_, cx| {
                                    let _ = wizard.update(cx, |this, cx| this.close(SetupOutcome::Open { team_id: this.team_id.clone() }, cx));
                                }))
                            })
                        })
                        .clone()
                });
                (doctor.is_some() || cloud.is_some() || card.is_some())
                    .then(|| v_flex().w_full().gap_4().children(doctor).children(cloud).children(card).into_any_element())
            }
            _ => None,
        };
        // team-setup.json FRAME: the centred column at most `frame.maxWidth`.
        v_flex()
            .w_full()
            .max_w(px(spec::frame_max_width()))
            .gap_4()
            .text_color(cx.theme().foreground)
            .children(has_head.then(|| div().w_full().min_w_0().child(self.head.clone())))
            .child(
                // ONE card ×4: the title, the native block, the document. The
                // welcome and done wear none.
                if matches!(self.step, SetupStep::Welcome | SetupStep::Done) {
                    div()
                } else {
                    crate::surface::glass_card().p_5()
                }
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .gap_4()
                .child(div().w_full().min_w_0().child(self.title.clone()))
                .children(native)
                .children(has_body.then(|| div().w_full().min_w_0().child(self.body.clone()))),
            )
            .children(has_foot.then(|| div().w_full().min_w_0().child(self.foot.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_ids(node: &Value, out: &mut Vec<String>) {
        match node {
            Value::Object(map) => {
                if let (Some(id), true) = (map.get("id").and_then(Value::as_str), map.contains_key("component")) {
                    out.push(id.to_string());
                }
                map.values().for_each(|v| collect_ids(v, out));
            }
            Value::Array(items) => items.iter().for_each(|v| collect_ids(v, out)),
            _ => {}
        }
    }

    fn trees(shape: &Shape) -> [Value; 4] {
        [head_tree(shape), title_tree(shape), body_tree(shape), foot_tree(shape)]
    }

    #[test]
    fn a_device_row_names_its_kind_and_state() {
        let device = |platform: Option<&str>, kind: &str, online| SetupDevice { device_id: "d".into(), label: "d".into(), kind: kind.into(), platform: platform.map(str::to_string), online, sandbox_decided: false, sandbox_ready: false, sandbox: false, shared_team_ids: Vec::new() };
        assert_eq!(device_status(&device(Some("linux"), "server", true), None), "Linux server · Online");
        assert_eq!(device_status(&device(None, "desktop", false), None), "Offline");
        assert_eq!(device_status(&device(Some("linux"), "cloud", true), Some("Suspended")), "Linux · Suspended");
    }

    /// Every step's documents parse as catalog trees and name each node once.
    #[test]
    fn every_step_document_parses() {
        let mut shapes = Vec::new();
        for entry in [SetupEntry::First, SetupEntry::NewTeam, SetupEntry::Join] {
            for step in setup_steps(entry) {
                let base = Shape { entry, step, can_back: true, ..Shape::default() };
                shapes.push(base.clone());
                shapes.push(Shape {
                    copy_from: true,
                    people: vec![("u1".into(), "Sam".into(), None, "Acme".into())],
                    devices: vec![("d1".into(), "hetzner".into())],
                    done: vec![("Board ACM".into(), Some("acme".into()))],
                    next: vec![("Connect GitHub".into(), "github".into())],
                    join: JoinShape::Ready(vec![("Sam".into(), None)]),
                    ..base.clone()
                });
                shapes.push(Shape { join: JoinShape::Refused(copy("join.used")), ..base });
            }
        }
        for shape in shapes {
            for tree in trees(&shape) {
                let parsed: Result<eui_core::NestedNode, _> = serde_json::from_value(tree.clone());
                assert!(parsed.is_ok(), "{shape:?}: {parsed:?}");
                let mut ids = Vec::new();
                collect_ids(&tree, &mut ids);
                let unique: HashSet<&String> = ids.iter().collect();
                assert_eq!(unique.len(), ids.len(), "{shape:?}: {ids:?}");
            }
        }
    }

    /// The footer's test ids are the fixture's.
    #[test]
    fn footer_carries_the_fixture_test_ids() {
        let shape = Shape { entry: SetupEntry::NewTeam, step: SetupStep::People, can_back: true, ..Shape::default() };
        let body = foot_tree(&shape).to_string();
        for key in ["advance", "skip", "back"] {
            assert!(body.contains(test_id(key)), "{key}");
        }
        // #EXP-2973: the empty people form only skips; a copied link continues.
        let only_skip = foot_tree(&Shape { primary: false, ..shape.clone() }).to_string();
        assert!(only_skip.contains(test_id("skip")) && !only_skip.contains(test_id("advance")));
        let only_primary = foot_tree(&Shape { skip: false, ..shape.clone() }).to_string();
        assert!(!only_primary.contains(test_id("skip")) && only_primary.contains(test_id("advance")));
        let head = head_tree(&shape).to_string();
        assert!(head.contains(test_id("close")) && head.contains(test_id("stepper")));
        // The welcome page has no stepper and no footer.
        let welcome = Shape::default();
        assert!(!head_tree(&welcome).to_string().contains(test_id("stepper")));
        assert!(!foot_tree(&welcome).to_string().contains(test_id("advance")));
    }
}
