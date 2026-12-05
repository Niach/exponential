//! Create-board dialog (masterplan-v3 §4.2 — mirror of
//! `apps/web/src/components/create-board-dialog.tsx`).
//!
//! The ×4 grouped board form (EXP-862, web `create-board-dialog.tsx`): ONE
//! identity row — icon picker, colour picker, name — over an
//! **auto-derived-but-editable prefix** row (`derivePrefix`, uppercased,
//! max 4), then the repository + branch picker rows as their own group, no
//! caption above any field; **no slug field** (server-derived) + the
//! **optional backing repository** picker (nullable `repository_id`). The repo picker
//! mirrors the web `GithubRepoPicker`: it offers the team's
//! already-connected registry repos AND, once the GitHub App is
//! installed, the user's installable GitHub repos to connect inline in the
//! same `boards.create` call; when the App is configured but not installed a
//! "Connect GitHub" button opens the browser install and an explicit Refresh
//! re-detects. Submit → `boards.create` (then a fire-and-forget
//! `onboarding.complete`); the close is gated on the new board appearing in
//! the synced collection (§4.1 create flows), so the sidebar row is there the
//! moment the dialog is gone. The
//! grant-model FORBIDDEN (403 + the server's "reconnect GitHub" hint)
//! surfaces a reconnect prompt.
//!
//! Opened by the sidebar's Boards `+` via the [`NewBoard`]
//! action; [`init`] owns the handler.

use std::rc::Rc;

use crate::controls::PointerMenuButtonExt as _;
use domain::team_setup::{copy as setup_copy, copy_with as setup_copy_with};
use eui_gpui::host::ActionEvent;
use eui_gpui::view::SurfaceView;
use serde_json::{json, Value};
use gpui::{
    div, px, size, App, AppContext as _, Entity, InteractiveElement as _, IntoElement,
    ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Window,
    Div,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    scroll::{Scrollbar, ScrollbarAxis},
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};
use serde::{Deserialize, Serialize};
use sync::Store;

use crate::controls::{glass_input, WebControl as _};
use crate::actions::NewBoard;
use crate::github_connect::{
    copy as gh_copy, fetch_github_repos, GithubRepo, GithubReposResult, Prerequisite,
};
use crate::native_dialog::{self, DialogContent, DialogSpec};
use crate::navigation::{screen_team_id, nav_for_window};
use crate::queries;
use crate::settings::open_url;
use crate::icons::registry;

/// Web default board color (`create-board-dialog.tsx`).
const DEFAULT_COLOR: &str = theme::tokens::swatch::ACCENT_DEFAULT;

/// Default curated icon for a new board (the plain kanban board glyph).
const DEFAULT_ICON: &str = "square-kanban";

/// A registry repo the new board can target (v4 §3.1 — every board is
/// backed by exactly one repository). Slim mirror of a `repositories.list`
/// row (`apps/web/src/lib/trpc/repositories.ts`).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoOption {
    id: String,
    full_name: String,
    /// `github` | `ecode`.
    #[serde(default)]
    provider: String,
    /// The repo's effective default branch (team pin folded in server-side) —
    /// EXP-712's Branch dropdown shows it when the board pins nothing.
    #[serde(default)]
    default_branch: Option<String>,
}

/// Server fetch state for the registry repo picker.
enum RepoLoad {
    Loading,
    /// The connected-repo list (possibly empty → fall through to the inline
    /// GitHub picker).
    Ready(Vec<RepoOption>),
    Failed,
}

/// Server fetch state for the inline GitHub-App repo picker
/// (`integrations.github.repos`).
enum GithubLoad {
    Loading,
    Ready(GithubReposResult),
    Failed,
}

/// The chosen backing repository — either an already-connected registry repo
/// (`{repositoryId}`) or a GitHub-App repo connected inline (`{fullName, …}`).
/// Both carry `full_name` so the trigger renders without a lookup.
#[derive(Clone)]
enum RepoChoice {
    Registry { id: String, full_name: String },
    Inline(GithubRepo),
}

impl RepoChoice {
    fn full_name(&self) -> &str {
        match self {
            RepoChoice::Registry { full_name, .. } => full_name,
            RepoChoice::Inline(repo) => &repo.full_name,
        }
    }

    /// The `boards.create` repository union arm this choice submits.
    fn to_input(&self) -> api::boards::BoardRepositoryInput {
        match self {
            RepoChoice::Registry { id, .. } => api::boards::BoardRepositoryInput::Registry {
                repository_id: id.clone(),
            },
            RepoChoice::Inline(repo) => api::boards::BoardRepositoryInput::Inline {
                full_name: repo.full_name.clone(),
                default_branch: (!repo.default_branch.is_empty())
                    .then(|| repo.default_branch.clone()),
                private: Some(repo.private),
            },
        }
    }
}

/// `repositories.list({teamId})` — the team's already-connected repos.
fn fetch_repositories(
    trpc: &api::TrpcClient,
    team_id: &str,
) -> Result<Vec<RepoOption>, api::ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }
    trpc.query_with_input("repositories.list", &Input { team_id })
}

/// Register the App-global [`NewBoard`] handler (call once from `ui::init`).
pub fn init(cx: &mut App) {
    cx.on_action(|_: &NewBoard, cx| {
        crate::navigation::on_active_window(cx, |window, cx| {
            let nav = nav_for_window(window, cx);
            let Some(team_id) = screen_team_id(&nav, cx) else {
                return;
            };
            open(window, cx, team_id);
        });
    });
}

/// Open the dialog for a team (a native window since EXP-284).
pub fn open(window: &mut Window, cx: &mut App, team_id: String) {
    // Web sm:max-w-[26rem] width; the form is tall (icon grid + swatches +
    // repo picker) — cap against the opener and scroll the body past the cap.
    // EXP-369: 560 → 640 so the whole form fits on a typical screen; the
    // pinned footer is what actually guarantees a reachable submit.
    let height = (window.viewport_size().height * 0.85).min(px(640.));
    let spec = DialogSpec::new("Create board", size(px(416.), height));
    native_dialog::open_dialog_window(window, cx, spec, move |window, cx| {
        let view = cx.new(|cx| CreateBoardDialogView::new(team_id, false, window, cx));
        let busy = view.clone();
        let submit = view.clone();
        DialogContent::new(view)
            // EXP-369: the view pins its own footer and scrolls only the form
            // — the shell's wrapper would scroll "Create board" out of reach.
            .self_scrolling()
            .can_close(move |cx| !busy.read(cx).submitting)
            .on_enter(move |window, cx| {
                submit.update(cx, |view, cx| view.submit(window, cx));
            })
    });
}

/// Emitted (embedded host only, EXP-367) once the created board is VISIBLE
/// in the synced collection — the onboarding wizard advances on it.
pub(crate) struct BoardCreated {
    pub prefix: String,
    /// The backing repository's `owner/name` (a new hosted one: its name).
    pub repository: Option<String>,
}

/// #EXP-2298 (team-setup.json BOARD): the Code choice of the team-setup
/// flow's board step — one catalog Radio instead of the picker rows:
/// newTeam's linked repositories first (`Use {repository}`), then a new
/// hosted repository (the default when none is linked), a GitHub one, none.
struct SetupCode {
    /// newTeam: the linked repositories are offered.
    offer_linked: bool,
    /// The person's pick; `None` = the default.
    choice: Option<CodeChoice>,
    /// A hosted repository created by a try whose board then failed: reused.
    hosted: Option<(String, String)>,
    radio: Entity<SurfaceView>,
    radio_last: Value,
    data_last: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CodeChoice {
    /// A linked repository's id.
    Use(String),
    Hosted,
    Github,
    None,
}

impl CodeChoice {
    fn value(&self) -> String {
        match self {
            Self::Use(id) => format!("use:{id}"),
            Self::Hosted => "hosted".into(),
            Self::Github => "github".into(),
            Self::None => "none".into(),
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "hosted" => Self::Hosted,
            "github" => Self::Github,
            "none" => Self::None,
            other => Self::Use(other.strip_prefix("use:")?.to_string()),
        })
    }
}

/// The Radio's rows (`(value, label)`) over the linked `(id, full name)`s.
pub(crate) fn code_options(linked: &[(String, String)]) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = linked
        .iter()
        .map(|(id, full_name)| (CodeChoice::Use(id.clone()).value(), setup_copy_with("board.repoUse", &[("repository", full_name)])))
        .collect();
    for (choice, key) in [(CodeChoice::Hosted, "board.repoHosted"), (CodeChoice::Github, "board.repoGithub"), (CodeChoice::None, "board.repoNone")] {
        options.push((choice.value(), setup_copy(key).to_string()));
    }
    options
}

/// The picked choice: the person's, else the first linked repository, else a
/// new hosted one.
pub(crate) fn picked_code(choice: Option<&CodeChoice>, linked: &[(String, String)]) -> CodeChoice {
    choice.cloned().unwrap_or_else(|| linked.first().map_or(CodeChoice::Hosted, |(id, _)| CodeChoice::Use(id.clone())))
}

/// The Radio's document (`/code/value` bound).
pub(crate) fn code_tree(linked: &[(String, String)]) -> Value {
    let options: Vec<Value> = code_options(linked).into_iter().map(|(value, label)| json!({"label": label, "value": value})).collect();
    json!({"id": "team-setup-repo", "component": "Radio",
        "props": {"label": setup_copy("board.repo"), "name": "team-setup-repo", "value": {"@path": "/code/value"}, "options": options},
        "on": {"change": {"event": {"name": "code"}}}})
}
impl gpui::EventEmitter<BoardCreated> for CreateBoardDialogView {}

pub struct CreateBoardDialogView {
    team_id: String,
    name: Entity<InputState>,
    prefix: Entity<InputState>,
    /// Curated icon name (`domain::contract::BOARD_ICON_VALUES`) chosen in
    /// the icon picker. Sent as `icon`.
    icon: &'static str,
    color: String,
    /// The chosen backing repository (v4 §3.1 — required to submit).
    repo_choice: Option<RepoChoice>,
    /// EXP-712: the board's branch pin — `None` = follow the repo's default.
    /// Reset whenever the repository selection changes (the pin belongs to
    /// the repo it was picked on).
    branch: Option<String>,
    /// `repositories.listBranches` for the SELECTED registry repo, fetched
    /// when the Branch menu first opens.
    branches: Option<(String, crate::board_form::BranchLoad)>,
    /// EXP-712: the select's trailing "Connect …" action expands the GitHub
    /// picker + its connect affordances underneath.
    connect_open: bool,
    /// Connected-repo list for the picker, fetched from `repositories.list`.
    repos: RepoLoad,
    /// Installable GitHub-App repos, fetched from `integrations.github.repos`.
    github: GithubLoad,
    /// Monotonic guard so a slow refetch can't clobber a newer Refresh.
    fetch_generation: u64,
    submitting: bool,
    /// EXP-1259 D8: Create board's pending face.
    pending: crate::feedback::Pending,
    /// FEED-79: a refused create that is about a FIELD (a taken name or
    /// prefix, an invalid prefix) — INVALID INPUT, under the group; every
    /// other failure is a toast.
    field_error: Option<SharedString>,
    /// EXP-367: hosted inside the onboarding wizard instead of a native
    /// dialog window — success EMITS [`BoardCreated`] instead of closing a
    /// dialog.
    embedded: bool,
    /// #EXP-2298: hosted by the team-setup flow (implies `embedded`): the
    /// Code Radio, the footer and the submit are the flow's.
    setup: Option<SetupCode>,
    focused_once: bool,
    /// EXP-369: the scrolling form pane, so the footer can stay pinned.
    /// Unused in `embedded` mode (the wizard column scrolls instead).
    body_scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl CreateBoardDialogView {
    pub(crate) fn new(
        team_id: String,
        embedded: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Backend API"));
        let prefix = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. API"));

        let mut subscriptions = Vec::new();
        // Web `handleNameChange`: every name edit re-derives the prefix.
        subscriptions.push(cx.subscribe_in(
            &name,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let derived = derive_prefix(&this.name.read(cx).value());
                    this.prefix
                        .update(cx, |state, cx| state.set_value(derived, window, cx));
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            },
        ));
        // Web prefix input: uppercased, maxLength 4 (the server cap, REV-4).
        subscriptions.push(cx.subscribe_in(
            &prefix,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let value = this.prefix.read(cx).value().to_string();
                    let normalized: String = value.to_uppercase().chars().take(4).collect();
                    if normalized != value {
                        this.prefix
                            .update(cx, |state, cx| state.set_value(normalized, window, cx));
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            },
        ));
        // EXP-368: the browser GitHub-connect hand-off ends in an
        // `exponential://github-connected` deep link that lands on the App —
        // adopt it here so the picker refreshes itself (success) or explains
        // the failure without the user pressing "I've connected".
        subscriptions.push(
            cx.observe_global::<crate::github_connect::GithubConnectSignal>(|this, cx| {
                let Some(outcome) = cx
                    .try_global::<crate::github_connect::GithubConnectSignal>()
                    .and_then(|signal| signal.outcome.clone())
                else {
                    return;
                };
                match outcome {
                    crate::github_connect::GithubConnectOutcome::Connected => {
                        // Same as the manual refresh: bypass the server's
                        // per-team repo cache (spawn_fetches clears the
                        // notice).
                        this.spawn_fetches(true, false, cx);
                    }
                    crate::github_connect::GithubConnectOutcome::Failed(code) => {
                        // Nothing changed server-side — no refetch.
                        this.connect_failed(crate::github_connect::connect_error_message(&code).into(), cx);
                    }
                }
            }),
        );
        // SLOP-25: the Connect/Reconnect GitHub hop's own hand-back
        // (`exponential://oauth-return?linked=github`).
        subscriptions.push(
            cx.observe_global::<crate::oauth::SignInLinkOutcome>(|this, cx| {
                match crate::github_connect::github_link_outcome(cx) {
                    Some(Ok(())) => this.spawn_fetches(true, false, cx),
                    Some(Err(message)) => this.connect_failed(message.to_string(), cx),
                    None => {}
                }
            }),
        );

        let mut this = Self {
            team_id,
            name,
            prefix,
            icon: DEFAULT_ICON,
            color: DEFAULT_COLOR.to_string(),
            repo_choice: None,
            branch: None,
            branches: None,
            connect_open: false,
            repos: RepoLoad::Loading,
            github: GithubLoad::Loading,
            fetch_generation: 0,
            submitting: false,
            pending: crate::feedback::Pending::default(),
            field_error: None,
            embedded,
            setup: None,
            focused_once: false,
            body_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        // Load the team's connected repos AND the installable GitHub-App
        // repos so the picker can offer both an existing registry repo and an
        // inline connect (a backing repo is required by the server, v4 §3.1).
        this.spawn_fetches(false, false, cx);
        this
    }

    /// #EXP-2298: the team-setup flow's board step: the name and prefix
    /// default from the team's name, the repository is the Code Radio.
    pub(crate) fn for_setup(
        team_id: String,
        team_name: &str,
        offer_linked: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        let mut this = Self::new(team_id, true, window, cx);
        this.name.update(cx, |state, cx| state.set_value(team_name.to_string(), window, cx));
        this.prefix.update(cx, |state, cx| state.set_value(derive_prefix(team_name), window, cx));
        let weak = cx.entity().downgrade();
        let on_action: Rc<dyn Fn(ActionEvent, &mut App)> = Rc::new(move |event, cx| {
            let value = event.payload.as_ref().and_then(|p| p["value"].as_str()).and_then(CodeChoice::parse);
            let Some(choice) = value else { return };
            let _ = weak.update(cx, |this, cx| this.pick_code(choice, cx));
        });
        let radio = crate::ci_run::mount("team-setup-repo", on_action, window, cx);
        this.setup = Some(SetupCode { offer_linked, choice: None, hosted: None, radio, radio_last: Value::Null, data_last: Value::Null });
        this
    }

    fn pick_code(&mut self, choice: CodeChoice, cx: &mut gpui::Context<Self>) {
        if let Some(setup) = &mut self.setup {
            setup.choice = Some(choice);
        }
        cx.notify();
    }

    /// newTeam: the GitHub repositories `teams.create` linked.
    fn linked_repositories(&self) -> Vec<(String, String)> {
        match (&self.setup, &self.repos) {
            (Some(setup), RepoLoad::Ready(repos)) if setup.offer_linked => {
                repos.iter().filter(|r| r.provider == "github").map(|r| (r.id.clone(), r.full_name.clone())).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The Radio's current pick (`None` outside the team-setup flow).
    fn code_choice(&self) -> Option<CodeChoice> {
        let setup = self.setup.as_ref()?;
        Some(picked_code(setup.choice.as_ref(), &self.linked_repositories()))
    }

    /// Whether Create board can go out: a name and a prefix, and the GitHub
    /// choice names its repository.
    pub(crate) fn can_submit(&self, cx: &App) -> bool {
        !self.name.read(cx).value().trim().is_empty()
            && !self.prefix.read(cx).value().trim().is_empty()
            && !self.submitting
            && (self.code_choice() != Some(CodeChoice::Github) || self.repo_choice.is_some())
    }

    pub(crate) fn is_submitting(&self) -> bool {
        self.submitting
    }

    /// (Re)fetch both the registry repos and the installable GitHub-App repos.
    /// `refresh` forces the server past its per-user repo cache — used by the
    /// explicit Refresh after the user connects the App in the browser.
    /// `attended` = the person pressed Refresh or Retry: only then does a
    /// failure toast (FEED-79); the load on open and the connect hand-backs
    /// fail quietly into the empty picker.
    fn spawn_fetches(&mut self, refresh: bool, attended: bool, cx: &mut gpui::Context<Self>) {
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        self.fetch_generation += 1;
        let generation = self.fetch_generation;
        self.repos = RepoLoad::Loading;
        self.github = GithubLoad::Loading;
        let team_id = self.team_id.clone();
        cx.spawn(async move |this, cx| {
            let (registry, github) = cx
                .background_executor()
                .spawn(async move {
                    let registry = fetch_repositories(&trpc, &team_id)
                        .map_err(|err| err.user_message());
                    let github = fetch_github_repos(&trpc, &team_id, refresh)
                        .map_err(|err| err.user_message());
                    (registry, github)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.fetch_generation != generation {
                    return; // superseded by a newer fetch
                }
                // FEED-79: a failed list = the empty picker + its Retry;
                // only a person's Refresh / Retry that fails toasts.
                let failure = registry.as_ref().err().or(github.as_ref().err()).cloned();
                if let Some(message) = failure {
                    crate::action_error::failed_load("the repositories", attended, Some(message), cx);
                }
                this.repos = match registry {
                    Ok(repos) => RepoLoad::Ready(repos),
                    Err(_) => RepoLoad::Failed,
                };
                this.github = match github {
                    Ok(result) => GithubLoad::Ready(result),
                    Err(_) => GithubLoad::Failed,
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn submit(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        let prefix = self.prefix.read(cx).value().trim().to_string();
        if !self.can_submit(cx) {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            crate::action_error::failed_action("create", "the board", Some("Not signed in.".into()), cx);
            return;
        };

        self.field_error = None;
        self.submitting = true;
        self.pending.start(cx);
        cx.notify();

        // A repository is optional on every board — send whatever was
        // picked, or nothing.
        // #EXP-2298: in the team-setup flow the Code Radio decides.
        let mut repository = self.repo_choice.as_ref().map(RepoChoice::to_input);
        let mut repository_name = self.repo_choice.as_ref().map(|choice| choice.full_name().to_string());
        let mut hosted = None;
        match self.code_choice() {
            Some(CodeChoice::Use(id)) => {
                repository_name = self.linked_repositories().into_iter().find(|(linked, _)| *linked == id).map(|(_, name)| name);
                repository = Some(api::boards::BoardRepositoryInput::Registry { repository_id: id });
            }
            Some(CodeChoice::Hosted) => {
                let repo_name = domain::team_setup::slug_preview(&name);
                let made = self.setup.as_ref().and_then(|s| s.hosted.clone()).filter(|(made, _)| *made == repo_name);
                repository = made.map(|(_, id)| api::boards::BoardRepositoryInput::Registry { repository_id: id });
                hosted = repository.is_none().then(|| repo_name.clone());
                repository_name = Some(repo_name);
            }
            Some(CodeChoice::None) => {
                repository = None;
                repository_name = None;
            }
            Some(CodeChoice::Github) | None => {}
        }
        // EXP-712: only meaningful with a repository (the server ignores it
        // otherwise) — and only when the board pins something OTHER than the
        // repo's own default.
        let default_branch = (self.setup.is_none() && repository.is_some())
            .then(|| self.branch.clone())
            .flatten();
        let mut input = api::boards::BoardsCreateInput {
            team_id: self.team_id.clone(),
            name,
            prefix: prefix.clone(),
            icon: Some(self.icon.to_string()),
            color: Some(self.color.clone()),
            repository,
            default_branch,
        };

        cx.spawn_in(window, async move |this, window| {
            let trpc = std::sync::Arc::new(trpc);
            // A new hosted repository comes first; a refusal keeps the form.
            if let Some(repo_name) = hosted {
                let (create_trpc, team_id, create_name) = (trpc.clone(), input.team_id.clone(), repo_name.clone());
                let made = window
                    .background_executor()
                    .spawn(async move { api::repositories::create(&create_trpc, &team_id, &create_name, Some("main"), None, None, None) })
                    .await;
                match made {
                    Ok(made) => {
                        let id = made.repository.id;
                        input.repository = Some(api::boards::BoardRepositoryInput::Registry { repository_id: id.clone() });
                        let _ = this.update(window, |this, _| {
                            if let Some(setup) = &mut this.setup {
                                setup.hosted = Some((repo_name, id));
                            }
                        });
                    }
                    Err(err) => {
                        let _ = this.update(window, |this, cx| {
                            this.submitting = false;
                            this.pending.finish();
                            crate::action_error::failed_action_err("create", "the repository", &err, cx);
                            cx.notify();
                        });
                        return;
                    }
                }
            }
            let result = window
                .background_executor()
                .spawn(async move {
                    let created = api::boards::boards_create(&trpc, &input);
                    // First board completes onboarding (web fires this after
                    // the onboarding create). Fire-and-forget: a repeat call on
                    // an already-onboarded user just no-ops, and a failure here
                    // must never block the create.
                    if created.is_ok() {
                        let _ = api::onboarding::complete(&trpc);
                    }
                    created
                })
                .await;

            match result {
                Ok(output) => {
                    // Seed the row from the mutation response (EXP-470): a
                    // board created in an EXISTING team echoes fast, but the
                    // onboarding wizard creates one in a just-created team
                    // whose boards shape is still mid-rotation — the seed
                    // makes the close instant either way.
                    let board_id = output.board.id.clone();
                    let seeded = output.board.team_id.clone().map(|team_id| {
                        let mut board = domain::rows::Board::seeded(
                            board_id.clone(),
                            team_id,
                            output.board.name.clone().unwrap_or_else(|| "New board".to_string()),
                        );
                        board.slug = output.board.slug.clone();
                        board.prefix = output.board.prefix.clone();
                        board.color = output.board.color.clone();
                        board.repository_id = output.board.repository_id.clone();
                        board.default_branch = output.board.default_branch.clone();
                        board
                    });
                    let boards = window
                        .update(|_, cx| {
                            let store = Store::global(cx).clone();
                            if let Some(seeded) = seeded {
                                store.collections().seed_board(seeded, cx);
                            }
                            store.collections().boards.clone()
                        })
                        .ok();
                    if let Some(boards) = boards {
                        queries::await_row_visible(&boards, &board_id, window).await;
                    }
                    let _ = this.update_in(window, |view, window, cx| {
                        if view.embedded {
                            // EXP-725: the LOCAL stamp is deliberately NOT
                            // made here — the wizard still has its invite and
                            // devices steps to run, and the stamp is what
                            // ends it. (The server-side complete above already
                            // fired, exactly like the web wizard.)
                            //
                            // The wizard host advances on the event; scope
                            // this window to the new board so the app lands
                            // on it once the wizard finishes.
                            view.submitting = false;
                            crate::navigation::set_active_board(window, cx, board_id.clone());
                            cx.emit(BoardCreated { prefix, repository: repository_name });
                            cx.notify();
                        } else {
                            // The server just completed onboarding — mirror
                            // the stamp locally (EXP-367; warm starts never
                            // re-fetch the session).
                            crate::onboarding::stamp_local_onboarding(cx);
                            native_dialog::close_then(window, cx, move |window, cx| {
                                // Scope the opener to the new board and surface
                                // its (empty) issue list in the sidebar.
                                crate::navigation::set_active_board(window, cx, board_id);
                                crate::sidebar::activate_tool(
                                    window,
                                    cx,
                                    crate::sidebar::ToolWindow::BoardIssues,
                                );
                            });
                        }
                    });
                }
                Err(err) => {
                    let _ = this.update_in(window, |this, window, cx| {
                        // Grant-model FORBIDDEN checked first: its copy pairs
                        // with the reconnect hand-off, never the generic box.
                        this.submitting = false;
                        this.pending.finish();
                        if is_grant_forbidden(&err) {
                            // FEED-79: the toast's one action is the
                            // Reconnect GitHub hop.
                            let dialog = cx.entity().downgrade();
                            let toast = crate::action_error::failed_toast(
                                "create",
                                "the board",
                                Some(gh_copy::ADD_FORBIDDEN.into()),
                            )
                            .action(gh_copy::RECONNECT_GITHUB, move |_, cx| {
                                let _ = dialog.update(cx, |this, cx| this.connect_github(cx));
                            });
                            crate::toast::show(toast, window, cx);
                            cx.notify();
                            return;
                        }
                        // A taken name/prefix or an invalid prefix stays
                        // under the fields; anything else is the toast (a
                        // create can duplicate, so no Retry).
                        let message = err.user_message();
                        match board_create_field_error(&message) {
                            Some(line) => this.field_error = Some(line.into()),
                            None => crate::action_error::failed_action(
                                "create",
                                "the board",
                                crate::action_error::description_of(&message),
                                cx,
                            ),
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
}

impl CreateBoardDialogView {
    /// The icon picker: the shared swatch-and-popover over the curated
    /// contract glyphs (EXP-575 — `crate::board_form`, also the per-board
    /// settings page).
    fn icon_picker(&self, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let view = cx.entity().clone();
        crate::board_form::icon_picker(
            "create-board",
            crate::icons::registry::PICKABLE_ICONS,
            Some(self.icon),
            Some(&self.color),
            false,
            move |name, _, cx| {
                let Some(name) = name else { return };
                view.update(cx, |this, cx| {
                    this.icon = name;
                    cx.notify();
                });
            },
            cx,
        )
    }

    /// The colour picker: the icon picker's twin over the swatch grid
    /// (EXP-862 — `crate::board_form`, also the per-board settings page).
    fn color_picker(&self, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let view = cx.entity().clone();
        crate::board_form::color_picker("create-board", &self.color, move |color, _, cx| {
            view.update(cx, |this, cx| {
                this.color = color.to_string();
                cx.notify();
            });
        }, cx)
    }

    /// EXP-862 (×4): the board's IDENTITY is ONE row — icon picker, colour
    /// picker, name — all three on the 32px control rung (web
    /// `BoardIdentityRow`, the settings page and the natives share the shape).
    fn identity_row(&self, window: &Window, cx: &mut gpui::Context<Self>) -> Div {
        crate::surface::glass_row_shell()
            .gap_2()
            .child(self.icon_picker(cx))
            .child(self.color_picker(cx))
            .child(
                div().flex_1().min_w_0().child(
                    crate::surface::glass_row_input(glass_input(&self.name, window, cx)).text_left(),
                ),
            )
    }

    /// The prefix as a grouped input row (web `BoardPrefixField`): the label
    /// leading, the value typed at the trailing edge.
    fn prefix_row(&self, window: &Window, cx: &mut gpui::Context<Self>) -> Div {
        crate::surface::glass_input_row(
            "Prefix",
            crate::surface::glass_row_input(glass_input(&self.prefix, window, cx)).into_any_element(),
            cx,
        )
    }

    /// EXP-712 — the board's **repository + branch** block (web parity:
    /// `components/board-repo-field.tsx`).
    ///
    /// EXP-862: ONE glass group of picker rows. The Repository row's value is
    /// "No repository", the team's connected repos, then a trailing "Connect
    /// another repository…" action that expands the existing GitHub
    /// connect/picker flow underneath the group. Directly beneath it — only
    /// once a repository is selected — the **Branch** row this board's coding
    /// sessions start from (the repo's default unless the board pins
    /// another). ONE caption line under the group.
    fn repository_field(&self, cx: &mut gpui::Context<Self>) -> gpui::AnyElement {
        let loading =
            matches!(self.repos, RepoLoad::Loading) && matches!(self.github, GithubLoad::Loading);
        let registry: Vec<RepoOption> = match &self.repos {
            RepoLoad::Ready(repos) => repos.clone(),
            _ => Vec::new(),
        };
        let github_result = match &self.github {
            GithubLoad::Ready(result) => Some(result),
            _ => None,
        };
        let has_repos = !registry.is_empty();

        // D8: still loading = the value's placeholder bar, never "Loading…".
        let label: Option<SharedString> = match (&self.repo_choice, loading) {
            (Some(choice), _) => Some(choice.full_name().to_string().into()),
            (None, true) => None,
            (None, false) => Some(crate::board_form::NO_REPOSITORY.into()),
        };
        let selected_full = self
            .repo_choice
            .as_ref()
            .map(|choice| choice.full_name().to_string());
        // An inline pick has no registry row yet, so the select renders it
        // itself — otherwise choosing it would blank the trigger.
        let inline_choice = match &self.repo_choice {
            Some(RepoChoice::Inline(repo)) => Some(repo.clone()),
            _ => None,
        };
        let connect_label = crate::board_form::connect_repository_label(has_repos);
        // FEED-79: a failed list's empty picker carries its Retry.
        let repos_failed = matches!(self.repos, RepoLoad::Failed);
        let view = cx.entity().clone();
        let menu_repos = registry.clone();
        // The trigger is the ROW's trailing value — no field chrome of its
        // own (`glass_picker_row` owns the padding and the hairline).
        let select = Button::new("board-repo-picker")
            .ghost()
            .cursor_pointer()
            .h_auto()
            .px_0()
            .py_0()
            .text_color(cx.theme().foreground.opacity(0.7))
            // EXP-697: NOT `.label()` — upstream draws that in a `flex_none`
            // box, so a long `owner/repo` wraps onto a second line.
            .child(match label {
                Some(label) => crate::surface::picker_value_label(label).into_any_element(),
                None => crate::feedback::skeleton_value("create-board-repo-placeholder", 120., cx),
            })
            // A grouped picker row ends in chevron-right ×4.
            .child(crate::surface::picker_row_chevron(cx))
            .pointer_menu(move |menu, _window, _cx| {
                let mut menu = crate::pickers::single_select_menu(menu.scrollable(true).max_h(px(320.)));
                {
                    let view = view.clone();
                    menu = menu.item(
                        crate::controls::pointer_label_item(crate::board_form::NO_REPOSITORY, false)
                            .checked(selected_full.is_none())
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| this.pick_repo(None, cx));
                            }),
                    );
                }
                for repo in &menu_repos {
                    let view = view.clone();
                    let choice = RepoChoice::Registry {
                        id: repo.id.clone(),
                        full_name: repo.full_name.clone(),
                    };
                    let checked = selected_full.as_deref() == Some(repo.full_name.as_str());
                    menu = menu.item(
                        crate::controls::pointer_label_item(SharedString::from(repo.full_name.clone()), false)
                            .icon(Icon::new(registry::UI_GITHUB))
                            .checked(checked)
                            .on_click(move |_, _, cx| {
                                let choice = choice.clone();
                                view.update(cx, |this, cx| this.pick_repo(Some(choice), cx));
                            }),
                    );
                }
                if let Some(repo) = &inline_choice {
                    menu = menu.item(
                        crate::controls::pointer_label_item(SharedString::from(repo.full_name.clone()), false)
                            .icon(Icon::new(registry::UI_GITHUB))
                            .checked(true),
                    );
                }
                if repos_failed {
                    let view = view.clone();
                    menu = menu.item(
                        crate::controls::pointer_label_item(crate::feedback::RETRY, false)
                            .icon(Icon::new(registry::UI_REFRESH))
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| this.spawn_fetches(true, true, cx));
                            }),
                    );
                }
                let view = view.clone();
                menu.item(
                    crate::controls::pointer_label_item(connect_label, false)
                        .icon(Icon::new(registry::UI_ADD))
                        .on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| {
                                this.connect_open = true;
                                cx.notify();
                            });
                        }),
                )
            });

        let mut rows = vec![crate::surface::glass_picker_row(
            "Default repository",
            None,
            select.into_any_element(),
            cx,
        )];
        if let Some(branch) = self.branch_field(&registry, cx) {
            rows.push(crate::surface::glass_picker_row("Branch", None, branch, cx));
        }

        let mut block = v_flex()
            .gap_2()
            .child(crate::surface::glass_group_rows(rows));
        if self.connect_open {
            block = block.child(self.connect_section(github_result, cx));
        }
        block
            .child(crate::board_form::board_repo_note(cx))
            .into_any_element()
    }

    /// #EXP-2298 (team-setup.json BOARD): the Code Radio; the GitHub row's
    /// connect flow (or its picked repository with Change) under it.
    fn setup_code_field(&mut self, cx: &mut gpui::Context<Self>) -> gpui::AnyElement {
        let linked = self.linked_repositories();
        let picked = self.code_choice().unwrap_or(CodeChoice::Hosted);
        if let Some(setup) = &mut self.setup {
            let data = json!({"value": picked.value()});
            crate::ci_run::show(&setup.radio, &mut setup.radio_last, code_tree(&linked), cx);
            if setup.data_last != data {
                crate::ci_run::set_data(&setup.radio, "/code", data.clone(), cx);
                setup.data_last = data;
            }
        }
        let mut column = v_flex().w_full().gap_4();
        if let Some(setup) = &self.setup {
            column = column.child(div().w_full().min_w_0().child(setup.radio.clone()));
        }
        if picked == CodeChoice::Github {
            column = column.child(match &self.repo_choice {
                Some(choice) => h_flex()
                    .gap_2()
                    .items_center()
                    .px_3()
                    .py_2()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .text_sm()
                    .child(Icon::new(registry::UI_GITHUB).xsmall().text_color(cx.theme().muted_foreground))
                    .child(div().flex_1().min_w_0().truncate().child(SharedString::from(choice.full_name().to_string())))
                    .child(
                        crate::surface::glass_pill_button("board-repo-change", crate::surface::PillSize::Sm, cx)
                            .label("Change")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_repo(None, cx))),
                    )
                    .into_any_element(),
                None => {
                    let github_result = match &self.github {
                        GithubLoad::Ready(result) => Some(result),
                        _ => None,
                    };
                    self.connect_section(github_result, cx)
                }
            });
        }
        column.into_any_element()
    }

    /// EXP-712's **Branch** row's VALUE — only once a repository is selected.
    /// A connected registry repo lists its branches live
    /// (`repositories.listBranches`); a repo picked for INLINE connect has no
    /// registry row to list against yet, so its row shows GitHub's default
    /// and unlocks after the board is created. EXP-862: the chromeless
    /// [`crate::board_form::branch_value_menu`], the settings page's twin.
    fn branch_field(
        &self,
        registry: &[RepoOption],
        cx: &mut gpui::Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let (repository_id, repo_default) = match self.repo_choice.as_ref()? {
            RepoChoice::Registry { id, .. } => (
                Some(id.clone()),
                registry
                    .iter()
                    .find(|repo| &repo.id == id)
                    .and_then(|repo| repo.default_branch.clone()),
            ),
            RepoChoice::Inline(repo) => (
                None,
                Some(repo.default_branch.clone()).filter(|branch| !branch.is_empty()),
            ),
        };
        let value = crate::repo_resolver::board_base_branch(
            self.branch.as_deref(),
            repo_default.as_deref(),
        )?;
        let repository_id = match repository_id {
            Some(id) => id,
            // Inline: nothing to list yet — show the repo's default, locked.
            None => {
                return Some(crate::board_form::branch_value_menu::<Self>(
                    "board-branch-picker",
                    value,
                    repo_default,
                    true,
                    |_, _| None,
                    |_, _| {},
                    |_, _, _| {},
                    cx,
                ))
            }
        };
        let fetch_id = repository_id.clone();
        let read_id = repository_id.clone();
        Some(crate::board_form::branch_value_menu::<Self>(
            "board-branch-picker",
            value,
            repo_default,
            false,
            move |this: &Self, _| {
                this.branches
                    .as_ref()
                    .filter(|(id, _)| id == &read_id)
                    .map(|(_, load)| load.clone())
            },
            move |this: &mut Self, cx| this.ensure_branches(fetch_id.clone(), cx),
            |this: &mut Self, pick, cx| {
                this.branch = pick;
                cx.notify();
            },
            cx,
        ))
    }

    /// Select a repository (or "No repository"). EXP-712: the branch pin
    /// belongs to the repo it was picked on, so every change resets it — the
    /// same rule `boards.setRepository` enforces server-side.
    fn pick_repo(&mut self, choice: Option<RepoChoice>, cx: &mut gpui::Context<Self>) {
        self.repo_choice = choice;
        self.branch = None;
        self.branches = None;
        self.connect_open = false;
        cx.notify();
    }

    /// Lazy `repositories.listBranches` for the selected repo (EXP-712) —
    /// kicked when the Branch menu opens, cached until the selection changes.
    fn ensure_branches(&mut self, repository_id: String, cx: &mut gpui::Context<Self>) {
        if crate::board_form::branches_settled_for(self.branches.as_ref(), &repository_id) {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        self.branches = Some((
            repository_id.clone(),
            crate::board_form::BranchLoad::Loading,
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let fetch_id = repository_id.clone();
            let result = cx
                .background_executor()
                .spawn(async move { api::repositories::list_branches(&trpc, &fetch_id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let load = match result {
                    Ok(out) => crate::board_form::BranchLoad::Ready(out.branches),
                    Err(err) => crate::board_form::branches_failed(&err),
                };
                this.branches = Some((repository_id, load));
                cx.notify();
            });
        })
        .detach();
    }

    /// The connect/picker flow the select's trailing action expands (SLOP-7,
    /// web `GithubRepoPicker`): a missing prerequisite names itself with its
    /// ONE fix — not linked → Connect GitHub, expired → Reconnect GitHub
    /// (the in-app link hop), not installed → Install the app (GitHub's
    /// install page) — then the viewer's push-able repos (connected inline by
    /// `boards.create`), the suspended notice, Refresh and Install on another
    /// account.
    fn connect_section(
        &self,
        github_result: Option<&GithubReposResult>,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let mut column = v_flex().gap_2();
        let prerequisite = github_result.map(GithubReposResult::prerequisite);
        let ready = prerequisite == Some(Prerequisite::Ready);
        let github_repos: Vec<GithubRepo> = github_result
            .filter(|_| ready)
            .map(|result| result.repos.clone())
            .unwrap_or_default();

        if !github_repos.is_empty() {
            let view = cx.entity().clone();
            column = column.child(
                Button::new("board-repo-github-picker")
                    .outline()
                    .cursor_pointer()
                    .small()
                    .w_full()
                    .icon(registry::UI_GITHUB)
                    .label("Select a GitHub repository\u{2026}")
                    .pointer_menu(move |menu, _window, _cx| {
                        let mut menu = menu.scrollable(true).max_h(px(320.));
                        for repo in &github_repos {
                            let view = view.clone();
                            let repo = repo.clone();
                            let title = if repo.private {
                                format!("{} \u{00b7} private", repo.full_name)
                            } else {
                                repo.full_name.clone()
                            };
                            menu = menu.item(
                                crate::controls::pointer_label_item(SharedString::from(title), false)
                                    .icon(Icon::new(registry::UI_GITHUB))
                                    .on_click(move |_, _, cx| {
                                        let choice = RepoChoice::Inline(repo.clone());
                                        view.update(cx, |this, cx| {
                                            this.pick_repo(Some(choice), cx)
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            );
        }

        // A prerequisite is missing: one sentence naming it, one button
        // fixing it (the "I've done that" re-list rides the actions row).
        if let (Some(result), Some(prerequisite)) = (github_result, prerequisite) {
            let (sentence, fix) = match prerequisite {
                Prerequisite::NotLinked => (
                    Some(gh_copy::PICKER_NOT_LINKED),
                    Some(
                        Button::new("board-repo-connect-gh")
                            .outline()
                            .cursor_pointer()
                            .small()
                            .icon(registry::UI_GITHUB)
                            .label(gh_copy::CONNECT_GITHUB)
                            .on_click(cx.listener(|this, _, _, cx| this.connect_github(cx))),
                    ),
                ),
                Prerequisite::Expired => (
                    Some(gh_copy::PICKER_RECONNECT_BANNER),
                    Some(
                        Button::new("board-repo-reconnect-gh")
                            .outline()
                            .cursor_pointer()
                            .small()
                            .icon(registry::UI_GITHUB)
                            .label(gh_copy::RECONNECT_GITHUB)
                            .on_click(cx.listener(|this, _, _, cx| this.connect_github(cx))),
                    ),
                ),
                Prerequisite::NotInstalled => (
                    Some(gh_copy::PICKER_NOT_INSTALLED),
                    result.install_url.clone().map(|url| {
                        Button::new("board-repo-install-gh")
                            .outline()
                            .cursor_pointer()
                            .small()
                            .icon(registry::UI_GITHUB)
                            .label(gh_copy::INSTALL_APP)
                            .on_click(move |_, _, cx| open_url(cx, url.clone()))
                    }),
                ),
                Prerequisite::NotConfigured | Prerequisite::Ready => (None, None),
            };
            if let Some(sentence) = sentence {
                let mut notice = notice_row(cx.theme().muted_foreground, sentence.into(), cx);
                if let Some(fix) = fix {
                    notice = notice.child(fix);
                }
                column = column.child(notice);
            }
        }

        // A suspended installation lists no repos and mints no tokens, and a
        // reconnect CANNOT fix it — only unsuspending on GitHub can (REV2-29).
        if let Some(result) = github_result.filter(|_| ready) {
            let suspended = result.suspended_picker_labels();
            if !suspended.is_empty() {
                let manage_url = result
                    .installations
                    .iter()
                    .find(|inst| inst.suspended)
                    .map(|inst| inst.manage_url.clone())
                    .filter(|url| !url.is_empty());
                let mut notice = notice_row(
                    cx.theme().danger,
                    SharedString::from(gh_copy::picker_suspended_banner(&suspended)),
                    cx,
                );
                if let Some(url) = manage_url {
                    notice = notice.child(
                        Button::new("board-repo-unsuspend-gh")
                            .outline()
                            .cursor_pointer()
                            .xsmall()
                            .label(gh_copy::MANAGE)
                            .on_click(move |_, _, cx| open_url(cx, url.clone())),
                    );
                }
                column = column.child(notice);
            } else if result.repos.is_empty() {
                column = column.child(notice_row(
                    cx.theme().muted_foreground,
                    gh_copy::NONE_PUSHABLE.into(),
                    cx,
                ));
            }
        }

        // A genuine fetch failure is quiet (FEED-79; Refresh below retries); an unconfigured
        // instance still says so here — the difference between "nothing to
        // connect" and "nothing can connect".
        if matches!(&self.github, GithubLoad::Ready(result) if !result.configured) {
            column = column.child(notice_row(
                cx.theme().muted_foreground,
                gh_copy::PICKER_NOT_CONFIGURED.into(),
                cx,
            ));
        }

        // Always offer the re-detect ("I've done that" while a prerequisite
        // is missing, Refresh once the list is live), plus — once installed —
        // the way to a second account/org.
        let prerequisite_missing = matches!(
            prerequisite,
            Some(Prerequisite::NotLinked | Prerequisite::Expired | Prerequisite::NotInstalled)
        );
        let mut actions = h_flex().gap_2().items_center().child(
            Button::new("board-repo-refresh")
                .ghost()
                .cursor_pointer()
                .xsmall()
                .label(if prerequisite_missing {
                    gh_copy::PICKER_CONNECTED_CHECK
                } else {
                    gh_copy::REFRESH
                })
                .on_click(cx.listener(|this, _, _, cx| this.spawn_fetches(true, true, cx))),
        );
        if let Some(url) = github_result
            .filter(|_| ready)
            .and_then(|result| result.install_url.clone())
        {
            actions = actions.child(
                Button::new("board-repo-install-another-gh")
                    .link()
                    .xsmall()
                    .label(gh_copy::INSTALL_ANOTHER)
                    .icon(registry::UI_EXTERNAL_LINK)
                    .on_click(move |_, _, cx| open_url(cx, url.clone())),
            );
        }
        column.child(actions).into_any_element()
    }

    /// Connect / Reconnect GitHub: the in-app link hop; the outcome lands as a
    /// [`crate::oauth::SignInLinkOutcome`] the constructor observes.
    fn connect_github(&mut self, cx: &mut gpui::Context<Self>) {
        cx.notify();
        crate::github_connect::connect_github(cx);
    }

    /// FEED-79 / EXP-368: the connect hand-back ended in an error — the
    /// error toast; Retry runs the hop again.
    fn connect_failed(&mut self, message: String, cx: &mut gpui::Context<Self>) {
        let dialog = cx.entity().downgrade();
        crate::action_error::failed_action_with_retry(
            "connect",
            "GitHub",
            Some(message),
            move |_, cx| {
                let _ = dialog.update(cx, |this, cx| this.connect_github(cx));
            },
            cx,
        );
        cx.notify();
    }
}

/// The prefix rule the server enforces (`boards.create`'s zod regex); its
/// validation error arrives as a JSON issue list, so the field says it in
/// these words (web `PREFIX_RULE`).
const PREFIX_RULE: &str = "Prefix must be 1-4 letters or digits, starting with a letter";

/// FEED-79 (web `boardCreateFieldError`): the line a refused create shows
/// under the fields — a taken name or prefix, an invalid prefix — else
/// `None` (a failed action, a toast).
fn board_create_field_error(message: &str) -> Option<String> {
    if message.contains("this name") || message.contains("this prefix") {
        return Some(message.to_string());
    }
    message.contains(PREFIX_RULE).then(|| PREFIX_RULE.to_string())
}

/// The dashed inline notice shape the connect flow uses for every hand-off.
fn notice_row(color: gpui::Hsla, message: SharedString, cx: &App) -> gpui::Div {
    h_flex()
        .flex_wrap()
        .gap_2()
        .items_center()
        .px_3()
        .py_2()
        .rounded(cx.theme().radius)
        .border_1()
        .border_dashed()
        .border_color(cx.theme().border)
        .text_sm()
        .text_color(color)
        .child(Icon::new(registry::UI_WARNING).xsmall())
        .child(div().flex_1().min_w_0().child(message))
}

impl Render for CreateBoardDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "CreateBoardDialogView").entered();
        if !self.focused_once {
            self.focused_once = true;
            self.name.update(cx, |state, cx| state.focus(window, cx));
        }

        // A repository is optional — only name + prefix gate submit.
        let disabled = !self.can_submit(cx);

        // EXP-862: one grouped form — identity (icon, colour, name) in ONE
        // row, then the prefix; the repository block brings its own group.
        // No captions above any field (web `create-board-dialog.tsx`).
        // #EXP-2502 (one card level): in the team-setup step card the rows are
        // the card's, hairline-divided, with no group frame of their own.
        let rows = vec![self.identity_row(window, cx), self.prefix_row(window, cx)];
        let group = if self.setup.is_some() {
            v_flex().w_full().min_w_0().children(
                rows.into_iter()
                    .enumerate()
                    .map(|(ix, row)| if ix == 0 { row } else { crate::surface::glass_row_divider(row) }),
            )
        } else {
            crate::surface::glass_group_rows(rows)
        };
        let mut form = v_flex()
            .gap_4()
            .child(group)
            .child(if self.setup.is_some() { self.setup_code_field(cx) } else { self.repository_field(cx) });

        if let Some(message) = self.field_error.clone() {
            form = form.child(crate::action_error::field_error(message, cx).px_1());
        }

        // The team-setup flow owns the footer (Back, Skip, Create board).
        if self.setup.is_some() {
            return form.into_any_element();
        }

        let footer = h_flex().flex_shrink_0().justify_end().child(
            self.pending.apply(
                Button::new("create-board-submit")
                    .primary().cursor_pointer()
                    .web_sm()
                    .label("Create board")
                    .disabled(disabled && !self.submitting)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                "Create board",
                cx,
            ),
        );

        // Embedded (onboarding wizard): the host column owns the scrolling and
        // has no definite height for `size_full` to resolve against — keep the
        // button in flow there.
        if self.embedded {
            return form.child(footer.pt_1()).into_any_element();
        }

        // EXP-369: full-height column — the FORM scrolls, "Create board" is
        // pinned to the dialog's bottom edge. Requires
        // [`DialogContent::self_scrolling`] (set in [`open`]), which hands
        // this root a definite-height box; without it the root collapses to
        // its content height and the footer scrolls away again.
        let body_scroll = self.body_scroll.clone();
        v_flex()
            .size_full()
            .gap_3()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("create-board-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&body_scroll)
                            .child(form),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .child(Scrollbar::new(&body_scroll).axis(ScrollbarAxis::Vertical)),
                    ),
            )
            .child(
                footer
                    .pt_3()
                    .border_t_1()
                    .border_color(cx.theme().border),
            )
            .into_any_element()
    }
}


/// Web `derivePrefix` (`lib/board.ts`): first letter of each
/// space/dash/underscore-separated word, uppercased, max 4 (the server cap,
/// REV-4).
pub(crate) fn derive_prefix(name: &str) -> String {
    name.split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter_map(|word| word.chars().next())
        .collect::<String>()
        .to_uppercase()
        .chars()
        .take(4)
        .collect()
}

/// The grant-model FORBIDDEN from `boards.create`'s inline `{fullName}`
/// arm: HTTP 403 whose message carries the server's "reconnect GitHub" hint
/// (`apps/web/src/lib/trpc/integrations.ts`).
pub(crate) fn is_grant_forbidden(err: &api::ApiError) -> bool {
    matches!(
        err,
        api::ApiError::Http { status: 403, message }
            if message.to_lowercase().contains("reconnect github")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FEED-79 (web `boardCreateFieldError`): a taken name or prefix and an
    /// invalid prefix stay under the fields; anything else is a toast.
    #[test]
    fn a_refused_create_names_its_field_or_toasts() {
        assert_eq!(
            board_create_field_error("A board with this name already exists").as_deref(),
            Some("A board with this name already exists")
        );
        assert_eq!(
            board_create_field_error("A board with this prefix already exists").as_deref(),
            Some("A board with this prefix already exists")
        );
        assert_eq!(
            board_create_field_error(&format!("[{{\"message\":\"{PREFIX_RULE}\"}}]")).as_deref(),
            Some(PREFIX_RULE)
        );
        assert_eq!(board_create_field_error("Internal server error"), None);
    }

    /// team-setup.json BOARD: linked repositories first, then hosted,
    /// GitHub, none; the first linked (else hosted) is the default.
    #[test]
    fn the_code_radio_follows_the_fixture() {
        let linked = vec![("r1".to_string(), "acme/web".to_string()), ("r2".to_string(), "acme/api".to_string())];
        let labels: Vec<String> = code_options(&linked).into_iter().map(|(_, label)| label).collect();
        assert_eq!(labels, ["Use acme/web", "Use acme/api", "New repository on Exponential", "Link a GitHub repository", "No code yet"]);
        assert_eq!(picked_code(None, &linked), CodeChoice::Use("r1".into()));
        assert_eq!(picked_code(None, &[]), CodeChoice::Hosted);
        assert_eq!(picked_code(Some(&CodeChoice::None), &linked), CodeChoice::None);
        for (value, _) in code_options(&linked) {
            assert_eq!(CodeChoice::parse(&value).map(|c| c.value()).as_deref(), Some(value.as_str()));
        }
        assert!(serde_json::from_value::<eui_core::NestedNode>(code_tree(&linked)).is_ok());
    }

    #[test]
    fn grant_forbidden_detected() {
        let grant = api::ApiError::Http {
            status: 403,
            message: "You don't have access to acme/repo on GitHub, or your connection is \
                      stale. Reconnect GitHub in team settings → Repositories to \
                      refresh which repositories you can access."
                .into(),
        };
        assert!(is_grant_forbidden(&grant));
    }

    #[test]
    fn derive_prefix_matches_web() {
        assert_eq!(derive_prefix("My Board"), "MB");
        assert_eq!(derive_prefix("backend-api"), "BA");
        assert_eq!(derive_prefix("a_b_c_d_e_f_g"), "ABCD");
        assert_eq!(derive_prefix(""), "");
        assert_eq!(derive_prefix("  spaced   out  "), "SO");
    }
}
