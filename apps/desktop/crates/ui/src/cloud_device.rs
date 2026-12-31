//! #EXP-2369 (`fixtures/cloud-device.json`, its last paragraph "THE CREATE
//! CARD"): the cloud device on the desktop. The pure rules are
//! [`domain::cloud_device`] (replayed over the fixture); this file draws
//! them with the components the app already has:
//!
//! - [`CloudCard`]: the FIRST card of the device-setup block (the Add device
//!   dialog, onboarding's devices step), the same chrome as the desktop and
//!   server cards: `create` = the tier rows + `copy.create`, `progress` = a
//!   Progress bar over the four steps with the readiness marks (a running
//!   device on a step too), `firstPrompt` (#EXP-2372) = the starter
//!   repository's row + `copy.firstPrompt`, which opens THE composer on it.
//! - the device page of a `cloud` device: [`header_badges`] (tier + state),
//!   [`gear_button`] (the `menu` items, Reset/Delete behind the destructive
//!   confirm, then Device settings), [`limit_alert`] and [`usage_section`].
//!
//! Every piece reads ONE [`CloudDeviceView`] through [`CloudDeviceSource`]:
//! live = the synced `cloud_devices` row (a device is a cloud device when a
//! row names its `devices` row) + the cached `cloud.status` (the plan: the
//! card shows with an active entitlement or a live device), actions through
//! `cloud.*`; the `cloud-device` specimen feeds the fixture's `specimen`
//! views (its actions stay the failed-action toast).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, px, AnyElement, App, Div, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};

pub(crate) use domain::cloud_device::{CloudDeviceView, CreateCard, CLOUD_DEVICE};
use domain::cloud_device::{self as model, ProgressStep, UsageRow};
use domain::rows::{CloudDeviceRow, DeviceRow};
use std::cell::RefCell;
use std::time::{Duration, Instant};

use crate::controls::{PointerMenuButtonExt as _, WebControl as _};
use crate::icons::registry;

/// A Usage row's meter width (wide: value + meter trailing on the row).
const METER_W: f32 = 160.;
/// The meter's track (the usage bars' own).
const METER_H: f32 = 6.;

// ---------------------------------------------------------------------------
// THE seam
// ---------------------------------------------------------------------------

/// What an action through the seam asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CloudAct {
    /// The tier, and the team the card is shown in (`cloud.create {teamId}`:
    /// its owner gets the starter repository, #EXP-2372).
    Create(String, Option<String>),
    Menu(String),
    Upgrade,
    OwnAccount,
}

impl CloudAct {
    /// The failed-action toast's `{verb}` / `{thing}`.
    fn words(&self) -> (String, String) {
        let c = &CLOUD_DEVICE.copy;
        let device = c.title.to_lowercase();
        match self {
            CloudAct::Create(..) => ("create".into(), device),
            CloudAct::Menu(key) => (key.clone(), device),
            CloudAct::Upgrade => ("upgrade".into(), device),
            CloudAct::OwnAccount => {
                let label = c.own_account.to_lowercase();
                let (verb, thing) = label.split_once(' ').unwrap_or((label.as_str(), ""));
                (verb.to_string(), thing.to_string())
            }
        }
    }
}

/// How long a `cloud.status` answer serves before the next render refetches.
const STATUS_TTL: Duration = Duration::from_secs(60);

/// The cached `cloud.status` of the active account (+ the one observer that
/// redraws on a `cloud_devices` delta).
#[derive(Default)]
struct StatusCache {
    account: Option<String>,
    status: Option<api::cloud::CloudStatus>,
    fetched: Option<Instant>,
    in_flight: bool,
    /// An action through [`CloudDeviceSource::act`] is running (a second
    /// press is a no-op until it answered).
    acting: bool,
    observed: Option<gpui::EntityId>,
    _observer: Option<gpui::Subscription>,
}

thread_local! {
    // The main thread's cache (every read and write happens on it).
    static STATUS: RefCell<StatusCache> = RefCell::new(StatusCache::default());
}

fn account_id(cx: &App) -> Option<String> {
    sync::Store::try_global(cx)?;
    crate::queries::active_account(cx).map(|account| account.id)
}

/// THE one typed source of the cloud device view (#EXP-2369): the synced
/// `cloud_devices` rows (a device IS a cloud device when a row names its
/// `devices` row, never by `devices.kind`) and the cached `cloud.status`
/// (the plan, server-only).
pub(crate) struct CloudDeviceSource;

impl CloudDeviceSource {
    /// The device-setup block or a device page is on screen: keep
    /// `cloud.status` fresh (fetched at once, again after [`STATUS_TTL`]) and
    /// redraw on every `cloud_devices` delta.
    pub(crate) fn watch(cx: &mut App) {
        let Some(store) = sync::Store::try_global(cx) else { return };
        let collection = store.collections().cloud_devices.clone();
        let account = account_id(cx);
        let observe = STATUS.with(|cache| cache.borrow().observed != Some(collection.entity_id()));
        if observe {
            let observer = cx.observe(&collection, |_, cx| cx.refresh_windows());
            STATUS.with(|cache| {
                let mut cache = cache.borrow_mut();
                cache.observed = Some(collection.entity_id());
                cache._observer = Some(observer);
            });
        }
        let fetch = STATUS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.account != account {
                cache.account = account.clone();
                cache.status = None;
                cache.fetched = None;
            }
            let stale = cache.fetched.is_none_or(|at| at.elapsed() >= STATUS_TTL);
            let go = account.is_some() && stale && !cache.in_flight;
            if go {
                cache.in_flight = true;
            }
            go
        });
        if fetch {
            fetch_status(account, cx);
        }
    }

    /// The active entitlement's tier (`None` = no plan, or not fetched yet).
    fn entitled_tier(cx: &App) -> Option<String> {
        let account = account_id(cx);
        STATUS.with(|cache| {
            let cache = cache.borrow();
            (cache.account == account).then(|| cache.status.as_ref()?.entitlement.as_ref().map(|e| e.tier.clone())).flatten()
        })
    }

    /// Whether the live block offers cloud devices at all (the create card's
    /// `enabled`): an active entitlement, or a live device already.
    pub(crate) fn enabled(cx: &App) -> bool {
        Self::entitled_tier(cx).is_some() || Self::mine_row(cx).is_some()
    }

    /// The signed-in person's own live `cloud_devices` row.
    fn mine_row(cx: &App) -> Option<CloudDeviceRow> {
        let store = sync::Store::try_global(cx)?;
        let me = crate::session_data::signed_in_user(cx)?;
        let rows = store.collections().cloud_devices.read(cx);
        rows.iter().find(|row| row.user_id == me && row.state != "deleted").cloned()
    }

    /// `row`'s view, its busy sessions counted on its `devices` row.
    fn view_of(row: &CloudDeviceRow, cx: &App) -> CloudDeviceView {
        let busy = sync::Store::try_global(cx)
            .and_then(|store| {
                let collections = store.collections();
                let device_row_id = row.device_row_id.as_deref()?;
                let device_id = collections.devices.read(cx).get(device_row_id)?.device_id.clone()?;
                Some(model::busy_sessions(collections.sessions.read(cx).iter(), &device_id))
            })
            .unwrap_or(0);
        model::view_of_row(row, busy)
    }

    /// The person's own cloud device, `None` = none.
    pub(crate) fn mine(cx: &App) -> Option<CloudDeviceView> {
        Self::mine_row(cx).map(|row| Self::view_of(&row, cx))
    }

    /// The live `cloud_devices` state of a synced device row (`None` = not a
    /// cloud device, or signed out, #EXP-2873): `login_reachable`'s `cloudState`.
    pub(crate) fn state_of(row: &DeviceRow, cx: &App) -> Option<String> {
        if row.is_signed_out() {
            return None;
        }
        let store = sync::Store::try_global(cx)?;
        let rows = store.collections().cloud_devices.read(cx);
        rows.iter()
            .find(|cloud| cloud.device_row_id.as_deref() == Some(row.id.as_str()) && cloud.state != "deleted")
            .map(|cloud| cloud.state.clone())
    }

    /// #EXP-2372: the person's own device's first prompt (`firstPrompt`: a
    /// starter repository and no session, ended ones included, on its
    /// machine yet). `team_id` = the team the card is shown in (the
    /// composer's team and the remote's slug while the repository row has
    /// not synced).
    pub(crate) fn first_prompt(team_id: Option<&str>, cx: &App) -> Option<FirstPrompt> {
        let row = Self::mine_row(cx)?;
        let store = sync::Store::try_global(cx)?;
        let collections = store.collections();
        let device_id = row
            .device_row_id
            .as_deref()
            .and_then(|id| collections.devices.read(cx).get(id).and_then(|device| device.device_id.clone()));
        let sessions = device_id.as_deref().map(|id| model::device_sessions(collections.sessions.read(cx).iter(), id)).unwrap_or(0);
        if !model::first_prompt(row.starter_repository_id.as_deref(), sessions) {
            return None;
        }
        let repository_id = row.starter_repository_id?;
        let (team_id, remote) = match collections.repository(&repository_id, cx) {
            Some(repo) => {
                let remote = domain::sidebar_tree::repository_clone_url(repo.provider(), &repo.full_name);
                (Some(repo.team_id), remote)
            }
            None => {
                let slug = team_id.and_then(|id| collections.teams.read(cx).get(id).and_then(|team| team.slug.clone()));
                (team_id.map(str::to_string), model::starter_remote(slug.as_deref().unwrap_or(&CLOUD_DEVICE.starter.name)))
            }
        };
        Some(FirstPrompt { team_id, repository_id: Some(repository_id), device_id, remote })
    }

    /// The view of a synced device row: the live `cloud_devices` row naming
    /// it (`None` = not a cloud device).
    pub(crate) fn view(row: &DeviceRow, cx: &App) -> Option<CloudDeviceView> {
        let store = sync::Store::try_global(cx)?;
        let cloud = store
            .collections()
            .cloud_devices
            .read(cx)
            .iter()
            .find(|cloud| cloud.device_row_id.as_deref() == Some(row.id.as_str()) && cloud.state != "deleted")
            .cloned()?;
        let busy = row
            .device_id
            .as_deref()
            .map(|device_id| model::busy_sessions(store.collections().sessions.read(cx).iter(), device_id))
            .unwrap_or(0);
        Some(model::view_of_row(&cloud, busy))
    }

    /// Runs `act`: `create` (the plan's tier) and the gear's actions on the
    /// person's own device through `cloud.*`; a refusal (its fixture copy)
    /// or any failure = the failed-action toast. Upgrade / own account never
    /// come here live ([`limit_alert`] opens the pricing page / the
    /// add-account dialog itself).
    pub(crate) fn act(act: CloudAct, cx: &mut App) {
        let (verb, thing) = act.words();
        let target = match &act {
            CloudAct::Create(_, team_id) => Err(team_id.clone()),
            CloudAct::Menu(key) => match Self::mine_row(cx) {
                Some(row) => Ok((key.clone(), row.id)),
                None => return crate::action_error::failed_action(&verb, &thing, None, cx),
            },
            CloudAct::Upgrade | CloudAct::OwnAccount => return crate::action_error::failed_action(&verb, &thing, None, cx),
        };
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            return crate::action_error::failed_action(&verb, &thing, None, cx);
        };
        if STATUS.with(|cache| std::mem::replace(&mut cache.borrow_mut().acting, true)) {
            return;
        }
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match target {
                        Err(team_id) => api::cloud::cloud_create(&trpc, team_id.as_deref()),
                        Ok((action, id)) => api::cloud::cloud_act(&trpc, &action, &id),
                    }
                })
                .await;
            STATUS.with(|cache| {
                let mut cache = cache.borrow_mut();
                cache.acting = false;
                // The plan's answer moves with the device (hours, device).
                cache.fetched = None;
            });
            cx.update(|cx| {
                if let Err(err) = result {
                    crate::action_error::failed_action_err(&verb, &thing, &err, cx);
                }
                cx.refresh_windows();
            });
        })
        .detach();
    }
}

/// #EXP-2372: what the `firstPrompt` card shows and opens: the starter
/// repository's remote, and the composer's team, repository and device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FirstPrompt {
    pub(crate) team_id: Option<String>,
    pub(crate) repository_id: Option<String>,
    /// The cloud device's `devices.device_id` (the composer's Device pick).
    pub(crate) device_id: Option<String>,
    pub(crate) remote: String,
}

impl FirstPrompt {
    /// The composer seed: the team, the repository and the device picked.
    pub(crate) fn seed(&self) -> crate::navigation::ChatSeed {
        crate::navigation::ChatSeed {
            team_id: self.team_id.clone(),
            repository_id: self.repository_id.clone(),
            device_id: self.device_id.clone(),
            ..Default::default()
        }
    }
}

/// Opens THE composer for `first` (closing the dialog the card sits in
/// first, the Add device dialog's).
pub(crate) fn open_first_prompt(first: &FirstPrompt, window: &mut Window, cx: &mut App) {
    let seed = first.seed();
    if crate::native_dialog::has_open_dialog(window, cx) {
        crate::native_dialog::close_then(window, cx, move |window, cx| crate::navigation::navigate_to_chat(window, cx, seed));
    } else {
        crate::navigation::navigate_to_chat(window, cx, seed);
    }
}

fn fetch_status(account: Option<String>, cx: &mut App) {
    let trpc = crate::queries::trpc_client(cx);
    cx.spawn(async move |cx| {
        let answer = match trpc {
            Some(trpc) => cx
                .background_executor()
                .spawn(async move { api::cloud::cloud_status(&trpc) })
                .await
                .map_err(|err| log::debug!("[ui] cloud.status failed (no create card): {err}"))
                .ok(),
            None => None,
        };
        let changed = STATUS.with(|cache| {
            let mut cache = cache.borrow_mut();
            cache.in_flight = false;
            if cache.account != account {
                return false;
            }
            cache.fetched = Some(Instant::now());
            // A failed read keeps the last answer.
            match answer {
                Some(status) if cache.status.as_ref() != Some(&status) => {
                    cache.status = Some(status);
                    true
                }
                _ => false,
            }
        });
        if changed {
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
}

/// A specimen's action: no device behind it, the failed-action toast.
fn specimen_act(act: CloudAct, cx: &mut App) {
    let (verb, thing) = act.words();
    crate::action_error::failed_action(&verb, &thing, None, cx);
}

/// Whether the live device-setup block draws the cloud card (`team_id` =
/// the team it is shown in).
pub(crate) fn live_card_shows(team_id: Option<&str>, cx: &mut App) -> bool {
    CloudDeviceSource::watch(cx);
    if !CloudDeviceSource::enabled(cx) {
        return false;
    }
    let mine = CloudDeviceSource::mine(cx);
    let first = CloudDeviceSource::first_prompt(team_id, cx).is_some();
    model::create_card(mine.as_ref().map(|v| v.state.as_str()), mine.as_ref().and_then(|v| v.step.as_deref()), first) != CreateCard::None
}

// ---------------------------------------------------------------------------
// The create card
// ---------------------------------------------------------------------------

/// The setup wizard's hook before the first prompt opens the composer (it
/// stamps onboarding complete and closes the wizard).
pub(crate) type BeforeFirstPrompt = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// The device-setup block's cloud card.
pub(crate) struct CloudCard {
    id: SharedString,
    /// The picked tier (`None` = `defaultTier`).
    selected: Option<String>,
    /// `Some` = a specimen's fixed view (`Some(None)` = no device); `None` =
    /// the seam's `mine()`.
    specimen: Option<Option<CloudDeviceView>>,
    /// The specimen's first prompt (its `firstPrompt` view).
    specimen_first: Option<FirstPrompt>,
    /// The team the card is shown in (`cloud.create {teamId}`).
    team_id: Option<String>,
    before_first_prompt: Option<BeforeFirstPrompt>,
}

impl CloudCard {
    pub(crate) fn live(id: &str, team_id: Option<String>) -> Self {
        Self { id: id.to_string().into(), selected: None, specimen: None, specimen_first: None, team_id, before_first_prompt: None }
    }

    pub(crate) fn specimen(id: &str, view: Option<CloudDeviceView>) -> Self {
        Self { id: id.to_string().into(), selected: None, specimen: Some(view), specimen_first: None, team_id: None, before_first_prompt: None }
    }

    /// The specimen's `firstPrompt` card (remote = `specimen.starterRemote`).
    pub(crate) fn specimen_first_prompt(id: &str, view: Option<CloudDeviceView>) -> Self {
        let first = FirstPrompt { team_id: None, repository_id: None, device_id: None, remote: CLOUD_DEVICE.specimen.starter_remote.clone() };
        Self { specimen_first: Some(first), ..Self::specimen(id, view) }
    }

    pub(crate) fn before_first_prompt(mut self, hook: BeforeFirstPrompt) -> Self {
        self.before_first_prompt = Some(hook);
        self
    }

    fn first_prompt(&self, cx: &App) -> Option<FirstPrompt> {
        match &self.specimen {
            Some(_) => self.specimen_first.clone(),
            None => CloudDeviceSource::first_prompt(self.team_id.as_deref(), cx),
        }
    }

    fn view(&self, cx: &App) -> Option<CloudDeviceView> {
        match &self.specimen {
            Some(view) => view.clone(),
            None => CloudDeviceSource::mine(cx),
        }
    }

    fn render_create(&self, cx: &mut gpui::Context<Self>) -> Div {
        let theme = cx.theme();
        let (muted, foreground) = (theme.muted_foreground, theme.foreground);
        // Live the tier is the plan's (`cloud.create` takes none): its row
        // ticked, the rows not pickable; the specimen picks.
        let live = self.specimen.is_none();
        let selected = if live { CloudDeviceSource::entitled_tier(cx) } else { self.selected.clone() };
        let rows = model::tier_rows(selected.as_deref());
        let pick = rows.iter().find(|row| row.selected).map(|row| row.key.clone()).unwrap_or_else(|| CLOUD_DEVICE.default_tier.clone());
        let team_id = self.team_id.clone();
        let list = v_flex().gap_2().children(rows.into_iter().enumerate().map(|(ix, row)| {
            let key = row.key.clone();
            let label = SharedString::from(format!("{} {}", row.label, row.spec));
            h_flex()
                .id(SharedString::from(format!("{}-tier-{ix}", self.id)))
                .role(gpui::Role::ListItem)
                .aria_label(label)
                .w_full()
                .min_w_0()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded(px(theme::tokens::radius::MD))
                .border_1()
                .border_color(if row.selected { foreground.opacity(0.7) } else { theme::tokens::glass::STROKE_CARD.to_hsla() })
                .when(!live, |this| {
                    this.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(key.clone());
                        cx.notify();
                    }))
                })
                .child(div().flex_shrink_0().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).text_color(foreground).child(SharedString::from(row.label)))
                .child(div().flex_1().min_w_0().truncate().text_sm().text_color(muted).child(SharedString::from(row.spec)))
                .when(row.selected, |this| this.child(Icon::new(registry::UI_CHECK).size_4().flex_shrink_0().text_color(foreground)))
        }));
        crate::device_setup::card_shell()
            .child(crate::device_setup::card_header(registry::UI_CLOUD, CLOUD_DEVICE.copy.title.clone()))
            .child(list)
            .child(
                h_flex().child(
                    Button::new(SharedString::from(format!("{}-create", self.id)))
                        .primary()
                        .web_sm()
                        .label(CLOUD_DEVICE.copy.create.clone())
                        .on_click(move |_, _, cx| {
                            let act = CloudAct::Create(pick.clone(), team_id.clone());
                            if live { CloudDeviceSource::act(act, cx) } else { specimen_act(act, cx) }
                        }),
                ),
            )
    }

    fn render_progress(&self, view: &CloudDeviceView, cx: &App) -> Div {
        let progress = view.create_progress();
        crate::device_setup::card_shell()
            .child(crate::device_setup::card_header(registry::UI_CLOUD, CLOUD_DEVICE.copy.title.clone()))
            .child(
                gpui_component::progress::Progress::new(SharedString::from(format!("{}-progress", self.id)))
                    .value((progress.value * 100.) as f32)
                    .accessibility_label(CLOUD_DEVICE.copy.title.clone()),
            )
            .child(v_flex().gap_2().children(progress.steps.iter().map(|step| step_row(step, cx))))
    }

    /// #EXP-2372: the title row, the starter repository's row, the primary
    /// `copy.firstPrompt`.
    fn render_first_prompt(&self, first: FirstPrompt, cx: &App) -> Div {
        let theme = cx.theme();
        let remote = SharedString::from(first.remote.clone());
        let repo_row = h_flex()
            .id(SharedString::from(format!("{}-repository", self.id)))
            .role(gpui::Role::ListItem)
            .aria_label(remote.clone())
            .w_full()
            .min_w_0()
            .items_center()
            .gap_3()
            // #EXP-2502: a plain row of the card, no box of its own.
            .py_1()
            .child(Icon::new(registry::UI_REPOSITORY).size_4().flex_shrink_0().text_color(theme.muted_foreground))
            .child(div().flex_1().min_w_0().truncate().text_sm().text_color(theme.foreground).child(remote));
        let live = self.specimen.is_none();
        let hook = self.before_first_prompt.clone();
        crate::device_setup::card_shell()
            .child(crate::device_setup::card_header(registry::UI_CLOUD, CLOUD_DEVICE.copy.title.clone()))
            .child(repo_row)
            .child(
                h_flex().child(
                    Button::new(SharedString::from(format!("{}-first-prompt", self.id)))
                        .primary()
                        .web_sm()
                        .label(CLOUD_DEVICE.copy.first_prompt.clone())
                        .on_click(move |_, window, cx| {
                            if !live {
                                return;
                            }
                            if let Some(hook) = hook.as_ref() {
                                hook(window, cx);
                            }
                            open_first_prompt(&first, window, cx);
                        }),
                ),
            )
    }
}

/// One step: its readiness mark, the label, the muted detail trailing.
fn step_row(step: &ProgressStep, cx: &App) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_2()
        .text_sm()
        .child(div().flex_shrink_0().size_4().flex().items_center().justify_center().child(step_mark(&step.status, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(if step.status == "pending" { muted } else { theme.foreground })
                .child(SharedString::from(step.label.clone())),
        )
        .children(step.detail.clone().map(|detail| div().flex_shrink_0().text_color(muted).child(SharedString::from(detail))))
}

/// The device-readiness marks: done = check, running = spinner, pending =
/// the dashed circle, error = the error mark.
fn step_mark(status: &str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    match status {
        "done" => Icon::new(registry::UI_CHECK).size_4().text_color(theme::tokens::GREEN.to_hsla()).into_any_element(),
        "running" => crate::feedback::Spinner::new().icon(registry::UI_LOADING).xsmall().into_any_element(),
        "error" => Icon::new(registry::UI_CLOSE).size_4().text_color(theme.danger).into_any_element(),
        _ => Icon::new(registry::STATUS_BACKLOG).size_4().text_color(theme.muted_foreground.opacity(0.7)).into_any_element(),
    }
}

impl Render for CloudCard {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "CloudCard").entered();
        if self.specimen.is_none() && !CloudDeviceSource::enabled(cx) {
            return div();
        }
        let view = self.view(cx);
        let first = self.first_prompt(cx);
        let card = model::create_card(view.as_ref().map(|v| v.state.as_str()), view.as_ref().and_then(|v| v.step.as_deref()), first.is_some());
        match (card, view, first) {
            (CreateCard::Create, _, _) => self.render_create(cx),
            (CreateCard::Progress, Some(view), _) => self.render_progress(&view, cx),
            (CreateCard::FirstPrompt, _, Some(first)) => self.render_first_prompt(first, cx),
            _ => div(),
        }
    }
}

// ---------------------------------------------------------------------------
// The device page
// ---------------------------------------------------------------------------

fn tone_color(tone: &str, cx: &App) -> gpui::Hsla {
    let theme = cx.theme();
    match tone {
        "success" => theme::tokens::GREEN.to_hsla(),
        "danger" => theme.danger,
        "warning" => theme::tokens::YELLOW.to_hsla(),
        "info" => theme::tokens::BLUE.to_hsla(),
        _ => theme.muted_foreground,
    }
}

/// The header's badges after the title: the tier (`tiers[tier].label`),
/// then the state (`stateBadge`, its tone as the dot).
pub(crate) fn header_badges(view: &CloudDeviceView, signed_out: bool, cx: &App) -> Vec<AnyElement> {
    let mut out = vec![crate::device_sandbox::tag_frame(cx).font_weight(gpui::FontWeight::SEMIBOLD).child(view.tier_label()).into_any_element()];
    if let Some(badge) = view.state_badge().filter(|_| !signed_out) {
        out.push(presence_badge(&badge, cx).into_any_element());
    }
    out
}

fn menu_icon(key: &str) -> crate::icons::ExpIcon {
    match key {
        "suspend" => registry::RUN_PAUSE,
        "restart" => registry::UI_REFRESH,
        "reset" => registry::RUN_RESUME,
        _ => registry::UI_DELETE,
    }
}

/// Reset and Delete confirm with the destructive confirm first.
fn confirm(key: &str, window: &mut Window, cx: &mut App) {
    let c = &CLOUD_DEVICE.copy;
    let (title, body, ok) = if key == "reset" {
        (&c.reset_title, &c.reset_body, &c.reset_confirm)
    } else {
        (&c.delete_title, &c.delete_body, &c.delete_confirm)
    };
    let key = key.to_string();
    let spec = crate::native_dialog::AlertSpec::new(ok.clone(), body.clone(), ok.clone())
        .question(title.clone())
        .ok_variant(gpui_component::button::ButtonVariant::Danger)
        .on_ok(move |_, cx| {
            CloudDeviceSource::act(CloudAct::Menu(key.clone()), cx);
            true
        });
    crate::native_dialog::open_alert(window, cx, spec);
}

/// What a menu row does.
pub(crate) fn run_menu_item(key: &str, destructive: bool, window: &mut Window, cx: &mut App) {
    if destructive {
        confirm(key, window, cx);
    } else {
        CloudDeviceSource::act(CloudAct::Menu(key.to_string()), cx);
    }
}

/// The gear (owner only): `menuItems(state)` in order (disabled ones
/// disabled, Reset/Delete destructive), then a separator and the device's
/// settings (`settings` = the row id it opens; `None` = no entry).
pub(crate) fn gear_button(id: &str, view: &CloudDeviceView, settings: Option<String>, cx: &App) -> crate::controls::PointerMenu<Button> {
    let items = view.menu_items();
    let settings_label = domain::sidebar_tree::sidebar_tree_copy().device_settings.clone();
    crate::controls::header_button(SharedString::from(id.to_string()), registry::NAV_SETTINGS, settings_label.clone(), cx).pointer_menu(
        move |menu, _window, cx| {
            let mut menu = menu;
            for item in items.iter() {
                let key = item.key.clone();
                let destructive = item.destructive;
                let row = if destructive && item.enabled {
                    crate::controls::danger_menu_item(item.label.clone(), Icon::new(menu_icon(&item.key)), cx)
                } else {
                    crate::controls::pointer_label_item(item.label.clone(), !item.enabled).icon(Icon::new(menu_icon(&item.key)))
                };
                menu = menu.item(row.disabled(!item.enabled).on_click(move |_: &gpui::ClickEvent, window, cx| run_menu_item(&key, destructive, window, cx)));
            }
            if let Some(row_id) = settings.clone() {
                menu = menu.separator().item(crate::controls::pointer_label_item(settings_label.clone(), false).icon(Icon::new(registry::NAV_SETTINGS)).on_click(
                    move |_: &gpui::ClickEvent, window, cx| {
                        crate::navigation::navigate(window, cx, crate::navigation::Screen::DeviceSettings { device_id: row_id.clone() });
                    },
                ));
            }
            menu
        },
    )
}

/// #EXP-2873: the signed-out notice's way to Reset, behind the gear's own
/// question.
pub(crate) fn reset_button(id: &str, view: &CloudDeviceView) -> Button {
    let enabled = view.menu_items().iter().any(|item| item.key == "reset" && item.enabled);
    Button::new(SharedString::from(id.to_string()))
        .outline()
        .web_sm()
        .label(CLOUD_DEVICE.copy.reset_confirm.clone())
        .disabled(!enabled)
        .on_click(|_, window, cx| confirm("reset", window, cx))
}

/// The menu's rows drawn statically (the specimen's open menu).
pub(crate) fn menu_rows(view: &CloudDeviceView, cx: &App) -> Div {
    let theme = cx.theme();
    let (muted, danger) = (theme.muted_foreground, theme.danger);
    let row = |icon: crate::icons::ExpIcon, label: String, color: gpui::Hsla| {
        h_flex()
            .h(px(crate::controls::MENU_ROW_H))
            .px_2()
            .gap_2()
            .items_center()
            .text_sm()
            .text_color(color)
            .child(Icon::new(icon).size_4().text_color(color))
            .child(SharedString::from(label))
    };
    let mut rows: Vec<Div> = view
        .menu_items()
        .into_iter()
        .map(|item| {
            let color = if !item.enabled {
                muted.opacity(0.6)
            } else if item.destructive {
                danger
            } else {
                theme.popover_foreground
            };
            row(menu_icon(&item.key), item.label, color)
        })
        .collect();
    rows.push(div().my_1().h(px(1.)).bg(theme.border));
    rows.push(row(registry::NAV_SETTINGS, domain::sidebar_tree::sidebar_tree_copy().device_settings.clone(), theme.popover_foreground));
    v_flex()
        .w(px(220.))
        .p_1()
        .rounded(px(theme::tokens::radius::MD))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .children(rows)
}

/// The inline Alert above Usage once the period's hours are used up: its
/// title, then its actions as buttons. `None` = hours left. `device` = the
/// device's `devices.device_id` (live; `None` = a specimen, inert buttons):
/// Upgrade opens the pricing page the way the weekly Alert does (#3931,
/// weekly-usage.json `upgradeUrl`), Use own account opens the add-account
/// dialog for THAT device (the page's Accounts `Add account`).
pub(crate) fn limit_alert(id: &str, view: &CloudDeviceView, device: Option<&str>, cx: &App) -> Option<Div> {
    let alert = view.limit_alert()?;
    let buttons = h_flex().flex_shrink_0().gap_2().children(alert.actions.into_iter().enumerate().map(|(ix, action)| {
        let act = if action.key == "upgrade" { CloudAct::Upgrade } else { CloudAct::OwnAccount };
        let button = Button::new(SharedString::from(format!("{id}-alert-{}", action.key))).web_sm().label(action.label);
        let device = device.map(str::to_string);
        (if ix == 0 { button.primary() } else { button.outline() }).on_click(move |_, window, cx| {
            cx.stop_propagation();
            match (&act, device.as_ref()) {
                (_, None) => specimen_act(act.clone(), cx),
                (CloudAct::OwnAccount, Some(device_id)) => crate::agent_login::open_add_account_dialog_for(device_id.clone(), window, cx),
                (_, Some(_)) => cx.open_url(&domain::weekly_usage::WEEKLY_USAGE.upgrade_url),
            }
        })
    }));
    Some(
        crate::controls::alert(crate::controls::AlertVariant::Default, Some(Icon::new(registry::UI_WARNING).text_color(theme::tokens::YELLOW.to_hsla())), cx)
            .items_center()
            .child(div().flex_1().min_w_0().child(crate::controls::alert_title(alert.title)))
            .child(buttons),
    )
}

fn usage_row(row: &UsageRow, cx: &App) -> Div {
    let theme = cx.theme();
    let severity = match row.tone.as_str() {
        "danger" => crate::usage_bar::Severity::Danger,
        "warning" => crate::usage_bar::Severity::Warning,
        _ => crate::usage_bar::Severity::Normal,
    };
    let percent = (row.fraction * 100.).round().clamp(0., 100.) as u8;
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .child(div().flex_1().min_w_0().truncate().text_sm().text_color(theme.foreground).child(SharedString::from(row.label.clone())))
        .child(div().flex_shrink_0().text_sm().text_color(theme.muted_foreground).child(SharedString::from(row.value.clone())))
        .child(div().flex_shrink_0().w(px(METER_W)).child(crate::usage_bar::meter(percent, severity, METER_H, cx)))
}

/// The `copy.usage` section: the page's section header over the three
/// `usageRows` (label leading; value + Meter trailing).
pub(crate) fn usage_section(view: &CloudDeviceView, cx: &App) -> Div {
    let rows: Vec<Div> = view.usage_rows().iter().map(|row| usage_row(row, cx)).collect();
    v_flex()
        .w_full()
        .min_w_0()
        .child(crate::surface::glass_section_header(CLOUD_DEVICE.copy.usage.clone(), None, cx))
        .child(crate::surface::glass_group_rows(rows))
}

/// The page's cloud block under the header: the limit Alert (when the hours
/// are used up), then Usage. `device` = [`limit_alert`]'s.
pub(crate) fn page_sections(id: &str, view: &CloudDeviceView, device: Option<&str>, cx: &App) -> Div {
    v_flex().w_full().min_w_0().gap_6().children(limit_alert(id, view, device, cx)).child(usage_section(view, cx))
}

// ---------------------------------------------------------------------------
// At a session, in lists
// ---------------------------------------------------------------------------

/// The cloud Alert's test id at a session (web `cloud-device-limit`).
pub(crate) const LIMIT_TEST_ID: &str = "cloud-device-limit";

/// The cloud view of the device a session runs on (`device_id` = the
/// session's `devices.device_id`; `None` = not a cloud device, or its
/// cloud_devices row is not synced).
pub(crate) fn session_view(device_id: Option<&str>, cx: &App) -> Option<CloudDeviceView> {
    let device_id = device_id?;
    let store = sync::Store::try_global(cx)?;
    let devices = store.collections().devices.read(cx);
    devices
        .iter()
        .filter(|row| row.device_id.as_deref() == Some(device_id))
        .find_map(|row| CloudDeviceSource::view(row, cx))
}

/// #EXP-2369 (cloud-device.json "AT A SESSION", `sessionAlert`): which ONE
/// Alert the dock's limit slot draws for `session_id` (the cloud one wins
/// over the weekly one) and whether Send is walled, with the session's cloud
/// view (`None` = not a cloud device).
pub(crate) fn session_alert(session_id: &str, device_id: Option<&str>, cx: &App) -> (model::SessionAlert, Option<CloudDeviceView>) {
    let view = session_view(device_id, cx);
    let weekly = crate::weekly_usage::view(session_id).is_some_and(|weekly| weekly.alert.is_some());
    let cloud = view.as_ref().map(|view| (view.tier.as_str(), view.active_seconds, view.period_end.as_str()));
    (model::session_alert(cloud, weekly), view)
}

/// Whether `session_id`'s Send is walled (`sessionAlert.sendDisabled`: the
/// weekly or the cloud Alert shows). Stop still stops.
pub(crate) fn session_send_disabled(session_id: &str, device_id: Option<&str>, cx: &App) -> bool {
    session_alert(session_id, device_id, cx).0.send_disabled
}

/// #EXP-2369 (cloud-device.json "PRESENCE IN LISTS", `devicePresence`): how a
/// device row in a list or sidebar draws, `online` = its heartbeat. A cloud
/// device that is not running = no live dot, not muted, its state badge. A
/// signed-out one is plain offline (#EXP-2873).
pub(crate) fn presence(row: &DeviceRow, online: bool, cx: &App) -> model::DevicePresence {
    if row.is_signed_out() {
        return model::device_presence(false, None);
    }
    let view = CloudDeviceSource::view(row, cx);
    model::device_presence(online, view.as_ref().map(|view| (view.state.as_str(), view.queued)))
}

/// The state badge of a list row (`devicePresence.badge`): the tone dot +
/// its label, the device page's state badge.
pub(crate) fn presence_badge(badge: &model::CloudBadge, cx: &App) -> Div {
    crate::device_sandbox::tag_frame(cx)
        .flex_shrink_0()
        .child(crate::surface::live_dot(tone_color(&badge.tone, cx), false))
        .child(SharedString::from(badge.label.clone()))
}

/// The cloud device's default glyph name (`kindIcon`).
pub(crate) fn kind_glyph_name() -> &'static str {
    model::kind_icon("cloud")
}

/// The cloud device's header glyph (`kindIcon`) when no icon was picked.
pub(crate) fn kind_glyph() -> crate::icons::ExpIcon {
    registry::icon_by_name(model::kind_icon("cloud")).unwrap_or(registry::UI_CLOUD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn act_words_read_the_fixture() {
        assert_eq!(CloudAct::Menu("reset".into()).words(), ("reset".into(), "cloud device".into()));
        assert_eq!(CloudAct::OwnAccount.words(), ("use".into(), "own account".into()));
        assert_eq!(CloudAct::Create("s".into(), None).words().0, "create");
    }

    #[test]
    fn the_kind_glyph_is_the_cloud() {
        assert!(matches!(kind_glyph(), crate::icons::ExpIcon::Cloud));
    }
}
