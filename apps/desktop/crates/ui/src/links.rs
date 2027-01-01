//! #EXP-1674: THE link opener ([`domain::app_link`], `fixtures/app-link.json`):
//! every clicked link on this client lands here (agent prose, documents, an
//! eApp's `Link`). A link only navigates: nothing here writes.
//!
//! The rule is [`domain::app_link::link_open_outcome`]: not a member of the
//! link's team = home + `copy.noAccess`; a page with no screen here = the
//! browser at its absolute URL; missing or unreadable = the screen's own
//! not-found state, else `copy.noAccess`; found = it opens wherever it
//! lives (#EXP-2782: no active team, never a switch).

use std::rc::Rc;

use domain::app_link::{
    app_path_team, card_link_opens, classify_app_link, classify_app_link_in_team, expand_team_link, link_open_outcome, link_team_id,
    AppLink, LinkOpenOutcome, NO_ACCESS,
};
use eui_core::host::TextLink;
use gpui::{App, Window};
use serde_json::Value;
use sync::Store;

use crate::navigation::{self, Screen};
use crate::settings::repo_page::RepoFocus;
use crate::settings::SettingsSection;

/// Where an in-app link lands.
enum Landing {
    Screen(Screen),
    Inbox,
    Issue { issue_id: String, board_id: String },
    Board { board_id: String },
    Plan { session_id: String, message_id: String },
    AppScreen {
        app_id: String,
        screen: String,
        params: serde_json::Map<String, Value>,
    },
    /// `None` = the Settings root.
    Settings(Option<SettingsSection>),
    /// #EXP-2742: THE repo page, on a tab or a link's PR, branch or commit.
    Repo { repository_id: String, focus: crate::settings::repo_page::RepoFocus },
}

/// What a link's target is on this client.
enum Target {
    Found(Landing),
    /// Missing or unreadable: the landing showing its not-found state, `None`
    /// when no screen has one (`copy.noAccess`).
    NotFound(Option<Landing>),
    /// No screen on this client.
    WebOnly,
}

/// A link with no surface team: `~/x` resolves against the window's active
/// team. The default of every markdown view.
pub(crate) fn open_agent_link(href: &str, window: &mut Window, cx: &mut App) {
    open_link(href, None, window, cx);
}

/// The `on_open_link` of a surface whose team is `team_id` (the team of the
/// message, issue or app holding the link); `None` = the active team.
pub(crate) fn link_opener(team_id: Option<String>) -> impl Fn(&str, &mut Window, &mut App) + 'static {
    move |href: &str, window: &mut Window, cx: &mut App| {
        open_link_for_team_id(href, team_id.as_deref(), window, cx);
    }
}

fn open_link_for_team_id(href: &str, team_id: Option<&str>, window: &mut Window, cx: &mut App) {
    let team_slug = team_id.and_then(|team_id| team_slug_by_id(team_id, cx));
    open_link(href, team_slug.as_deref(), window, cx);
}

/// `HostPolicy::open_url` of the eApp `source_app`: the eUI URL policy already
/// allowed `url` and made it absolute (`~/x` against the app's `link_base`).
/// In-app goes through the opener (on the active window: the host is mid-update
/// here), a link at another app's screen only through that app's `exposed`
/// contract; anything else the policy allowed goes to the OS opener, as it
/// always did.
pub(crate) fn app_url_opener(source_app: Option<String>) -> Rc<dyn Fn(&str, &mut App)> {
    Rc::new(move |url: &str, cx: &mut App| {
        let origin = link_origin(cx);
        let link = classify_app_link(url, &origin);
        if matches!(link, AppLink::External { .. } | AppLink::Ignore) {
            cx.open_url(url);
            return;
        }
        let url = url.to_string();
        let source_app = source_app.clone();
        navigation::on_active_window(cx, move |window, cx| {
            let opened = match source_app.as_deref() {
                Some(source) => cross_app_link(link, source, cx),
                None => Some(link),
            };
            match opened {
                Some(link) => open_in_app(link, absolute_url(&url, None, &origin), window, cx),
                None => no_access(window, cx),
            }
        });
    })
}

/// #EXP-1674 (eUI `cross_app_target`, host-router.json `crossApp`): a link an
/// app's surface opens: any target but another app's screen as it is; another
/// app's only through its `exposed` contract, with the params it declares.
/// `None` = `copy.noAccess`, the same for a missing app. A person's URL or an
/// agent's chat link never comes here.
fn cross_app_link(link: AppLink, source_app: &str, cx: &App) -> Option<AppLink> {
    if !matches!(link, AppLink::AppHome { .. } | AppLink::AppScreen { .. }) {
        return Some(link);
    }
    let (team_slug, app_slug, screen, params) = match &link {
        AppLink::AppHome { team_slug, app_slug } => (team_slug.clone(), app_slug.clone(), None, None),
        AppLink::AppScreen { team_slug, app_slug, screen, params } => (team_slug.clone(), app_slug.clone(), Some(screen.clone()), Some(params)),
        _ => return None,
    };
    let team_id = team_id_by_slug(&team_slug, cx)?;
    let app = crate::apps_view::find_app(&app_slug, Some(team_id.as_str()), cx)
        .filter(|app| app.row.as_ref().is_none_or(|row| row.team_id.as_deref() == Some(team_id.as_str())))?;
    if app.id == source_app {
        return Some(link.clone());
    }
    let package = (app.published_version > 0).then(|| app.row.as_ref().and_then(|row| row.package.clone())).flatten().unwrap_or(Value::Null);
    let asked = params.map(|params| Value::Object(params.iter().map(|(key, value)| (key.clone(), Value::String(value.clone()))).collect()));
    let target = eui_core::host::cross_app_target(&package, screen.as_deref(), asked.as_ref()).ok()?;
    let params = target.params.into_iter().filter_map(|(key, value)| value.as_str().map(|value| (key, value.to_string()))).collect();
    Some(AppLink::AppScreen { team_slug, app_slug, screen: target.screen, params })
}

/// #EXP-1674 (plan-card.json): `HostPlugin::open_url` of a chat card in
/// `team_id` (`None` = the active team): in-app and https only. `url` is
/// absolute: the URL policy expanded `~/x` against the card's `link_base`.
pub(crate) fn open_card_url(url: &str, team_id: Option<String>, cx: &mut App) {
    let origin = link_origin(cx);
    let href = url.to_string();
    navigation::on_active_window(cx, move |window, cx| {
        let team = team_id
            .and_then(|team_id| team_slug_by_id(&team_id, cx))
            .or_else(|| active_team_slug(window, cx));
        if card_link_opens(&href, &origin, team.as_deref()) {
            open_link(&href, team.as_deref(), window, cx);
        }
    });
}

/// #EXP-1674: the `link_base` (`/t/<team>/`) of a surface in `team_id` (`None` =
/// the active team): what `~/x` expands against in the URL policy.
pub(crate) fn team_link_base(team_id: Option<&str>, cx: &App) -> Option<String> {
    let team_id = match team_id {
        Some(team_id) => team_id.to_string(),
        None => {
            let window = cx.active_window()?;
            navigation::screen_team_id(&navigation::nav_for_window_id(window.window_id(), cx)?, cx)?
        }
    };
    let team = team_slug_by_id(&team_id, cx)?;
    expand_team_link("~/", Some(&team))
}

/// #VAPP-258 (`catalog/host.json` markdown): a Markdown block image's
/// natural size when it is one of the team's synced attachments (the row's
/// probed width × height); `None` = the fixed box.
pub(crate) fn markdown_image_size(src: &str, cx: &App) -> Option<(f32, f32)> {
    crate::markdown::attachment_natural_size(src, cx)
}

/// #VAPP-258: a one-link Markdown paragraph pointing at a synced attachment
/// as a video / audio / file block (by its content type; the name = its
/// filename); `None` = the paragraph stays.
pub(crate) fn markdown_attachment(href: &str, cx: &App) -> Option<eui_gpui::host::MarkdownAttachment> {
    use enet_core::sealed_file::FileDisplay;
    if let Some(file) = crate::sealed_files::info(href) {
        let kind = match file.display {
            FileDisplay::Picture => return None,
            FileDisplay::Video => "video",
            FileDisplay::Audio => "audio",
            FileDisplay::Download => "file",
        };
        return Some(eui_gpui::host::MarkdownAttachment { kind: kind.into(), name: file.name });
    }
    let id = crate::markdown::image_url::attachment_id_from_src(href)?;
    let row = Store::try_global(cx)?.collections().attachments.read(cx).get(id).cloned()?;
    let content_type = row.content_type.unwrap_or_default();
    let kind = if content_type.starts_with("video/") {
        "video"
    } else if content_type.starts_with("audio/") {
        "audio"
    } else if content_type.starts_with("image/") {
        return None;
    } else {
        "file"
    };
    Some(eui_gpui::host::MarkdownAttachment { kind: kind.into(), name: row.filename.filter(|n| !n.is_empty()).unwrap_or_else(|| "Attachment".into()) })
}

/// #EXP-1674 / #EXP-2742: a `hostLinks` Text's links (a Row subtitle, a
/// card) by THE tokenizer ([`domain::inline_refs::inline_text_links`]): every
/// token a plain link, a `#IDENT` that resolves in `team_id` (`None` = the
/// active team) through its OWN team (#EXP-2079); `None` = no link.
pub(crate) fn issue_text_links(text: &str, team_id: Option<&str>, cx: &App) -> Option<Vec<TextLink>> {
    if !text.contains(['#', '~', ':']) {
        return None;
    }
    let team_id = match team_id {
        Some(team_id) => team_id.to_string(),
        None => {
            let window = cx.active_window()?;
            navigation::screen_team_id(&navigation::nav_for_window_id(window.window_id(), cx)?, cx)?
        }
    };
    let team = team_slug_by_id(&team_id, cx)?;
    let team_of = |identifier: &str| -> Option<String> {
        let (_, board_id) = issue_by_identifier(&team_id, identifier, cx)?;
        let own = Store::try_global(cx)
            .and_then(|store| store.collections().boards.read(cx).get(&board_id).map(|board| board.team_id.clone()))
            .and_then(|team_id| team_slug_by_id(&team_id, cx));
        Some(own.unwrap_or_else(|| team.clone()))
    };
    let links = domain::inline_refs::inline_text_links(text, &link_origin(cx), Some(&team), team_of)?;
    Some(links.into_iter().map(|(text, href)| TextLink { text, href, chip: None }).collect())
}

/// THE opener. `team_slug` = the surface's team; `None` = the active team's.
pub(crate) fn open_link(href: &str, team_slug: Option<&str>, window: &mut Window, cx: &mut App) {
    let origin = link_origin(cx);
    if crate::sealed_files::open_href(crate::sealed_files::relative(href, Some(&origin)), window, cx) {
        return;
    }
    let team = team_slug.map(str::to_string).or_else(|| active_team_slug(window, cx));
    // #EXP-2549 (settings-nav.json `dialog` `linkCases`): every settings
    // URL opens the Settings dialog on its page over what shows.
    // #EXP-3001: but a design system's old settings link is its page.
    let link = classify_app_link_in_team(href, &origin, team.as_deref());
    let design_system = matches!(link, AppLink::DesignSystems { .. } | AppLink::DesignSystem { .. });
    if !design_system && open_settings_link(href, &origin, team.as_deref(), window, cx) {
        return;
    }
    match link {
        AppLink::Ignore => log::info!("link ignored: {href}"),
        AppLink::External { url } => crate::markdown::open_link_href(&url),
        link => open_in_app(link, absolute_url(href, team.as_deref(), &origin), window, cx),
    }
}

/// #EXP-2549: a settings link (`/settings[/<id>]`, `/t/<team>/settings[/<id>[/<sub>]]`,
/// `/devices/<id>/settings`, `~/settings/<id>`, also on this instance's
/// origin) resolved by `settings_dialog::link_target` and opened in the
/// dialog. `false` = not a settings link.
fn open_settings_link(href: &str, origin: &str, team_slug: Option<&str>, window: &mut Window, cx: &mut App) -> bool {
    use domain::settings_dialog as sd;
    let href = href.trim();
    let path = match href.strip_prefix(origin).filter(|_| !origin.is_empty()) {
        Some(rest) if rest.starts_with('/') => rest,
        _ => href,
    };
    let this_device = crate::device_page::this_device_row_id(cx);
    let platform = crate::settings::dialog::PLATFORM;
    // The link's team first (who the owner check is for), then the page.
    let Some(probe) = sd::link_target(path, platform, true, false, team_slug, this_device.as_deref()) else {
        return false;
    };
    let team_id = probe.team.as_deref().and_then(|slug| team_id_by_slug(slug, cx));
    let owner = team_id.as_deref().is_some_and(|team| crate::settings::is_owner(cx, team));
    let Some(target) = sd::link_target(path, platform, owner, false, team_slug, this_device.as_deref()) else {
        return false;
    };
    let page = target.page.unwrap_or_else(|| "account".to_string());
    let sub = target.sub.as_deref().and_then(|sub| crate::settings::dialog::sub_section(&page, sub, team_id.as_deref(), cx));
    let section = match sub.or_else(|| crate::settings::dialog::section_for_page(&page)) {
        // `device:<id>` of a steer id names its row.
        Some(crate::settings::SettingsSection::Device(id)) => crate::settings::dialog::device_section(&id, cx),
        Some(section) => section,
        None => return false,
    };
    crate::settings::open_settings_section(window, cx, section, team_id);
    true
}

fn open_in_app(link: AppLink, url: Option<String>, window: &mut Window, cx: &mut App) {
    // A link naming a team this viewer does not sync is not a member's. A
    // page outside any team (`/admin`) has no team to be a member of.
    let (member, team_id) = match link_team(&link) {
        Some(slug) => {
            let team_id = team_id_by_slug(&slug, cx);
            (team_id.is_some(), team_id)
        }
        None => (true, None),
    };
    // #EXP-2282 (app-link.json `sessionTeamCases`): a session or plan link
    // lands in the session's own synced team (the link's team is the
    // surface's guess: an Assistant card's `~/` = its chat's first team).
    let team_id = match (member, session_landing_team(&link, team_id.as_deref(), cx)) {
        (true, Some(landing)) => Some(landing),
        _ => team_id,
    };
    let target = resolve(&link, team_id.as_deref(), cx);
    // #EXP-2270 (issue-move.json OLD LINKS): a moved issue opens where it is
    // now, also under a team this viewer is not in.
    let (member, target) = match (&target, moved_issue(&link, team_id.as_deref(), cx)) {
        (Target::NotFound(_), Some((issue_id, board_id, _))) => (true, Target::Found(Landing::Issue { issue_id, board_id })),
        _ => (member, target),
    };
    let (found, web_only) = match &target {
        Target::Found(_) => (true, false),
        Target::NotFound(_) => (false, false),
        Target::WebOnly => (true, true),
    };
    // #EXP-2782: no active team: a readable link opens wherever it lives.
    match (link_open_outcome(member, found, web_only), target) {
        (LinkOpenOutcome::NoAccess, _) => {
            no_access(window, cx);
            navigation::navigate(window, cx, Screen::Home);
        }
        (LinkOpenOutcome::Browser, _) => match url {
            Some(url) => crate::markdown::open_link_href(&url),
            None => log::info!("link has no absolute url: {link:?}"),
        },
        (LinkOpenOutcome::NotFound, Target::NotFound(Some(landing))) => land_held(landing, window, cx),
        (LinkOpenOutcome::NotFound, _) => no_access(window, cx),
        (LinkOpenOutcome::Open, Target::Found(landing)) => land_held(landing, window, cx),
        (LinkOpenOutcome::Open, _) => {}
    }
}

/// #EXP-2282: the team a session or plan link lands in
/// ([`domain::app_link::session_link_team`]); `None` = not a session link,
/// or not found (the link's own team then says so).
fn session_landing_team(link: &AppLink, link_team: Option<&str>, cx: &App) -> Option<String> {
    let (AppLink::Session { session_id, .. } | AppLink::Plan { session_id, .. }) = link else {
        return None;
    };
    let row = crate::session_data::session(session_id, cx)?;
    let me = crate::session_data::signed_in_user(cx);
    let mine = me.is_some() && row.user_id == me;
    domain::app_link::session_link_team(link_team?, Some((row.team_id.as_deref(), mine)), &crate::session_data::synced_team_ids(cx))
}

fn no_access(window: &mut Window, cx: &mut App) {
    crate::toast::show(crate::toast::Toast::error(NO_ACCESS), window, cx);
}

/// The team a link names.
fn link_team(link: &AppLink) -> Option<String> {
    match link {
        AppLink::Issue { team_slug, .. }
        | AppLink::IssueRef { team_slug, .. }
        | AppLink::Board { team_slug, .. }
        | AppLink::Session { team_slug, .. }
        | AppLink::Plan { team_slug, .. }
        | AppLink::Chats { team_slug }
        | AppLink::Agent { team_slug, .. }
        | AppLink::AgentHome { team_slug }
        | AppLink::Inbox { team_slug }
        | AppLink::Devices { team_slug }
        | AppLink::Settings { team_slug, .. }
        | AppLink::AppHome { team_slug, .. }
        | AppLink::AppScreen { team_slug, .. }
        | AppLink::Repo { team_slug, .. }
        | AppLink::Pull { team_slug, .. }
        | AppLink::Branch { team_slug, .. }
        | AppLink::Commit { team_slug, .. }
        | AppLink::DesignSystems { team_slug }
        | AppLink::DesignSystem { team_slug, .. }
        | AppLink::CiRun { team_slug, .. } => Some(team_slug.clone()),
        AppLink::App { path } => app_path_team(path),
        AppLink::External { .. } | AppLink::Ignore => None,
    }
}

fn found(screen: Screen) -> Target {
    Target::Found(Landing::Screen(screen))
}

/// The link's target in `team_id` (`None` = no team of the viewer's).
fn resolve(link: &AppLink, team_id: Option<&str>, cx: &App) -> Target {
    // Every other page of this instance: this client has no screen for it.
    if matches!(link, AppLink::App { .. }) {
        return Target::WebOnly;
    }
    let Some(team_id) = team_id else {
        return Target::NotFound(None);
    };
    match link {
        AppLink::Issue { identifier, .. } | AppLink::IssueRef { identifier, .. } => {
            match issue_by_identifier(team_id, identifier, cx) {
                Some((issue_id, board_id)) => Target::Found(Landing::Issue { issue_id, board_id }),
                None => Target::NotFound(None),
            }
        }
        AppLink::Board { board_slug, .. } => match board_by_slug(team_id, board_slug, cx) {
            Some(board_id) => Target::Found(Landing::Board { board_id }),
            None => Target::NotFound(None),
        },
        AppLink::Session { session_id, .. } => session_target(
            session_id,
            team_id,
            Landing::Screen(navigation::session_screen_for(session_id, cx)),
            cx,
        ),
        // A plan page waits for its message and has no not-found state; the
        // session route's stands in.
        AppLink::Plan { session_id, message_id, .. } => {
            let plan = Landing::Plan {
                session_id: session_id.clone(),
                message_id: message_id.clone(),
            };
            match session_target(session_id, team_id, plan, cx) {
                Target::NotFound(Some(_)) => Target::NotFound(Some(Landing::Screen(Screen::Session {
                    session_id: session_id.clone(),
                }))),
                target => target,
            }
        }
        AppLink::Chats { .. } => found(Screen::Chats),
        AppLink::Agent { agent_id, .. } => {
            let agent = crate::session_data::agent_def(&crate::agent_screen::resolve_agent_id(agent_id, cx), cx);
            let screen = Screen::Agent {
                agent_id: agent_id.clone(),
            };
            match agent {
                None => Target::NotFound(Some(Landing::Screen(screen))),
                Some(row) if row.team_id.as_deref().is_none_or(|team| team == team_id) => found(screen),
                // #EXP-1987: the viewer's own Assistant opens from every team
                // (after the move it lives in their personal team).
                Some(row) if crate::teams_pick::is_my_assistant(&row, cx) => found(screen),
                Some(_) => Target::NotFound(None),
            }
        }
        // The team's agent page is HOME (EXP-1294).
        AppLink::AgentHome { .. } => found(Screen::Home),
        // #FEED-191: the Inbox is the header's popover.
        AppLink::Inbox { .. } => Target::Found(Landing::Inbox),
        AppLink::Devices { .. } => found(Screen::Device { device_id: String::new() }),
        AppLink::Settings { section, .. } if section.is_empty() => Target::Found(Landing::Settings(None)),
        // `settings-nav.json` `visible: owner`: not an owner reads as missing.
        AppLink::Settings { section, .. }
            if matches!(section.as_str(), "general" | "widget")
                && !crate::settings::is_owner(cx, team_id) =>
        {
            Target::NotFound(None)
        }
        AppLink::Settings { section, .. } => match crate::settings::section_for_link(section) {
            Some(section) => Target::Found(Landing::Settings(Some(section))),
            None => Target::WebOnly,
        },
        AppLink::AppHome { app_slug, .. } => {
            app_target(app_slug, team_id, |app| Landing::Screen(Screen::AppRun { app }), cx)
        }
        AppLink::AppScreen { app_slug, screen, params, .. } => app_target(
            app_slug,
            team_id,
            |app_id| Landing::AppScreen {
                app_id,
                screen: screen.clone(),
                params: params
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::String(value.clone())))
                    .collect(),
            },
            cx,
        ),
        // #EXP-1804 + #EXP-2742: THE CI run page, the job selected, when
        // the run is the team's synced one.
        AppLink::CiRun { run_id, job_id, .. } => {
            let synced = Store::try_global(cx).is_some_and(|store| {
                store.collections().ci_runs.read(cx).get(run_id).is_some_and(|run| run.team_id.as_deref().is_none_or(|team| team == team_id))
            });
            if synced {
                found(Screen::CiRun { run_id: run_id.clone(), job: job_id.clone() })
            } else {
                Target::NotFound(None)
            }
        }
        // #EXP-2742 (app-link.json OPENING): THE repo page of a synced
        // repository of the team, never GitHub. A PR link names its
        // repository by `pullLinkRepo` (#EXP-2738), the others by
        // `repoLinkRepo` (the slug first).
        AppLink::Repo { repo, tab, .. } => repo_target(repo, false, team_id, RepoFocus::Tab(tab.clone()), cx),
        AppLink::Pull { repo, number, .. } => repo_target(repo, true, team_id, RepoFocus::Pull(*number as i64), cx),
        AppLink::Branch { repo, git_ref, .. } => repo_target(repo, false, team_id, RepoFocus::Branch(git_ref.clone()), cx),
        AppLink::Commit { repo, sha, .. } => repo_target(repo, false, team_id, RepoFocus::Commit(sha.clone()), cx),
        AppLink::DesignSystems { .. } => found(Screen::DesignSystems { team_id: team_id.to_string() }),
        AppLink::DesignSystem { design_system_id, .. } => {
            let screen = Screen::DesignSystem { id: design_system_id.clone() };
            match crate::settings::design_systems::system_row(cx, design_system_id) {
                // The page says it is not there.
                None => Target::NotFound(Some(Landing::Screen(screen))),
                Some(row) if row.team_id.as_deref() == Some(team_id) => found(screen),
                Some(_) => Target::NotFound(None),
            }
        }
        AppLink::App { .. } | AppLink::External { .. } | AppLink::Ignore => Target::NotFound(None),
    }
}

/// #EXP-2742: the repository of `team_id` a link names (`by_pull` = by
/// [`domain::repo_page::pull_link_repo`], else `repo_link_repo`).
fn repo_target(name: &str, by_pull: bool, team_id: &str, focus: RepoFocus, cx: &App) -> Target {
    let Some(store) = Store::try_global(cx) else { return Target::NotFound(None) };
    let rows: Vec<domain::rows::RepositoryRow> = store.collections().repositories.read(cx).iter().filter(|repo| repo.team_id == team_id).cloned().collect();
    let repos: Vec<domain::repo_page::PullLinkRepo> = rows.iter().map(link_repo).collect();
    let team_slug = team_slug_by_id(team_id, cx).unwrap_or_default();
    let found = if by_pull {
        domain::repo_page::pull_link_repo(&repos, &team_slug, name, domain::repo_page::pull_link_key)
    } else {
        domain::repo_page::repo_link_repo(&repos, &team_slug, name, domain::repo_page::pull_link_key)
    };
    match found.and_then(|repo| repos.iter().position(|r| std::ptr::eq(r, repo))) {
        Some(index) => Target::Found(Landing::Repo { repository_id: rows[index].id.clone(), focus }),
        None => Target::NotFound(None),
    }
}

/// A `sessions` row of `team_id`. A row of ANOTHER team under this team's
/// slug is unreadable here: `copy.noAccess`, since its own screen would open it.
fn session_target(session_id: &str, team_id: &str, landing: Landing, cx: &App) -> Target {
    match crate::session_data::session(session_id, cx) {
        None => Target::NotFound(Some(landing)),
        Some(row) if row.team_id.as_deref().is_none_or(|team| team == team_id) => Target::Found(landing),
        // #EXP-1987: the viewer's own session in a team that does not sync
        // (the Assistant's chat in their personal team) opens from every team.
        Some(row)
            if crate::session_data::in_team_or_personal(
                &row,
                team_id,
                &crate::session_data::synced_team_ids(cx),
                crate::session_data::signed_in_user(cx).as_deref(),
            ) =>
        {
            Target::Found(landing)
        }
        Some(_) => Target::NotFound(None),
    }
}

/// An app of `team_id` by slug. A slug only ANOTHER team has must not reach
/// the run view (it resolves slugs against the active team).
fn app_target(app_slug: &str, team_id: &str, landing: impl FnOnce(String) -> Landing, cx: &App) -> Target {
    let app = crate::apps_view::find_app(app_slug, Some(team_id), cx)
        .filter(|app| app.row.as_ref().is_none_or(|row| row.team_id.as_deref() == Some(team_id)));
    match app {
        Some(app) => Target::Found(landing(app.id)),
        None if crate::apps_view::find_app(app_slug, None, cx).is_some() => Target::NotFound(None),
        None => Target::NotFound(Some(Landing::Screen(Screen::AppRun {
            app: app_slug.to_string(),
        }))),
    }
}

/// One held move on a New issue page (EXP-1212): the switch and the landing
/// together, or neither.
fn land_held(landing: Landing, window: &mut Window, cx: &mut App) {
    navigation::leave_held(window, cx, None, move |window, cx| land(landing, window, cx));
}

fn land(landing: Landing, window: &mut Window, cx: &mut App) {
    match landing {
        Landing::Screen(screen) => navigation::navigate(window, cx, screen),
        Landing::Inbox => crate::inbox_popover::open(window, cx),
        Landing::Issue { issue_id, board_id } => {
            navigation::open_issue_scoped(window, cx, issue_id, board_id, None);
        }
        Landing::Board { board_id } => {
            navigation::set_active_board(window, cx, board_id.clone());
            navigation::navigate(window, cx, Screen::BoardIssues { board_id });
        }
        Landing::Plan { session_id, message_id } => crate::plan_page::open(&session_id, &message_id, window, cx),
        Landing::AppScreen { app_id, screen, params } => {
            crate::app_screen::open_app_screen(window, cx, app_id, screen, params);
        }
        // #EXP-2549: Settings is the window's dialog (eDE too: over the
        // page the link was followed from).
        Landing::Repo { repository_id, focus } => {
            crate::settings::repo_page::request_focus(&repository_id, focus, cx);
            navigation::navigate(window, cx, Screen::Repository { repository_id });
        }
        Landing::Settings(section) => {
            if let Some(section) = section {
                crate::sidebar::select_settings_section(window, cx, section);
            }
            navigation::open_settings_dialog(window, cx);
        }
    }
}

/// #EXP-2742 (inline-refs.json `world`): what the viewer has SYNCED in
/// `team_id`'s scope (a chat teams key reads several, #EXP-2079), for THE
/// tokenizer's chips. `issue` answers through `resolver` (the view's memo).
pub(crate) struct StoreWorld<'a> {
    pub team_id: String,
    pub resolver: Option<crate::markdown::RefResolver>,
    /// Without a `resolver`, issues resolve against the store (else they
    /// stay text: a view that resolves nothing).
    pub fallback: bool,
    pub cx: &'a App,
}

impl StoreWorld<'_> {
    /// #EXP-2079: the rows of the chat teams, plus the viewer's own rows of
    /// a team they do not sync (the Assistant and its conversation).
    fn in_scope(&self, row_team: &str) -> bool {
        domain::agent_settings::chat_teams_has(&self.team_id, row_team)
            || (self.team_id.contains(domain::agent_settings::CHAT_TEAMS_SEPARATOR) && team_slug_by_id(row_team, self.cx).is_none())
    }

    fn repository_rows(&self) -> Vec<domain::rows::RepositoryRow> {
        let Some(store) = Store::try_global(self.cx) else { return Vec::new() };
        let repos = store.collections().repositories.read(self.cx);
        repos.iter().filter(|repo| domain::agent_settings::chat_teams_has(&self.team_id, &repo.team_id)).cloned().collect()
    }
}

/// A repository row as the link resolvers read it (a missing slug = none).
pub(crate) fn link_repo(repo: &domain::rows::RepositoryRow) -> domain::repo_page::PullLinkRepo {
    domain::repo_page::PullLinkRepo {
        slug: repo.slug.clone().unwrap_or_default(),
        full_name: repo.full_name.clone(),
        provider: repo.provider.clone().unwrap_or_else(|| "github".to_string()),
    }
}

impl domain::inline_refs::InlineRefWorld for StoreWorld<'_> {
    fn issue(&self, identifier: &str) -> Option<(String, String)> {
        let resolver = match &self.resolver {
            Some(resolver) => resolver.clone(),
            None if self.fallback && Store::try_global(self.cx).is_some() => crate::markdown::RefResolver::from_store(self.team_id.clone()),
            None => return None,
        };
        (resolver.issue_chip)(identifier, self.cx).map(|chip| (identifier.to_string(), chip.title))
    }

    fn member(&self, email: &str) -> Option<String> {
        let resolver = self.resolver.as_ref()?;
        (resolver.member_name)(email, self.cx)
    }

    fn session(&self, id: &str) -> Option<Option<String>> {
        crate::session_data::session(id, self.cx).filter(|row| row.team_id.as_deref().is_some_and(|team| self.in_scope(team))).map(|row| row.title)
    }

    fn board(&self, slug: &str) -> Option<String> {
        let store = Store::try_global(self.cx)?;
        let boards = store.collections().boards.read(self.cx);
        let in_scope = |board: &&domain::rows::Board| domain::agent_settings::chat_teams_has(&self.team_id, &board.team_id);
        boards
            .iter()
            .filter(in_scope)
            .find(|board| board.slug.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(slug)))
            // #EXP-2767: a slug the board went by names it too.
            .or_else(|| boards.iter().filter(in_scope).find(|board| board.previous_slugs.iter().any(|old| old == slug)))
            .map(|board| board.name.clone())
    }

    fn board_prefixes(&self) -> Vec<(String, Vec<String>)> {
        board_prefixes_in(&self.team_id, self.cx)
    }

    fn agent(&self, id: &str) -> Option<String> {
        crate::session_data::agent_def(id, self.cx).filter(|row| row.team_id.as_deref().is_some_and(|team| self.in_scope(team))).and_then(|row| row.name)
    }

    fn repos(&self) -> Vec<domain::repo_page::PullLinkRepo> {
        self.repository_rows().iter().map(link_repo).collect()
    }

    fn pull(&self, repo: &domain::repo_page::PullLinkRepo, number: u64) -> Option<domain::inline_refs::InlinePull> {
        let id = self.repository_rows().into_iter().find(|row| link_repo(row) == *repo)?.id;
        let store = Store::try_global(self.cx)?;
        let pulls = store.collections().pull_requests.read(self.cx);
        let pull = pulls.iter().find(|pull| pull.repository_id.as_deref() == Some(id.as_str()) && pull.number == Some(number as i64))?;
        Some(domain::inline_refs::InlinePull { title: pull.title.clone(), state: pull.state.clone().unwrap_or_default() })
    }

    fn ci_run(&self, id: &str) -> Option<domain::inline_refs::InlineCiRun> {
        let store = Store::try_global(self.cx)?;
        let collections = store.collections();
        let runs = collections.ci_runs.read(self.cx);
        let run = runs.get(id).filter(|run| run.team_id.as_deref().is_none_or(|team| self.in_scope(team)))?;
        let jobs = collections.ci_jobs.read(self.cx);
        let jobs: Vec<domain::rows::CiJobRow> = jobs.in_group(&run.id).cloned().collect();
        Some(domain::inline_refs::InlineCiRun {
            name: run.name.clone(),
            number: run.number.unwrap_or(0),
            status: domain::ci_run::ci_run_status(&run.state, run.conclusion.as_deref(), &jobs),
        })
    }

    fn ci_job(&self, id: &str) -> Option<domain::inline_refs::InlineCiJob> {
        let store = Store::try_global(self.cx)?;
        let jobs = store.collections().ci_jobs.read(self.cx);
        let job = jobs.get(id).filter(|job| job.team_id.as_deref().is_none_or(|team| self.in_scope(team)))?;
        Some(domain::inline_refs::InlineCiJob {
            run_id: job.run_id.clone(),
            name: job.check.clone(),
            status: domain::ci_run::ci_job_status(&job.status, job.conclusion.as_deref()),
        })
    }
}

/// #EXP-2742 (inline-refs.json `proseCases`): read-only markdown with every
/// bare app URL that chips rewritten to its `~/` shorthand, in `team_id`'s
/// scope. Display text only.
pub(crate) fn inline_app_urls(text: &str, team_id: Option<&str>, cx: &App) -> String {
    let Some(team_id) = team_id.filter(|_| text.contains("://")) else {
        return text.to_string();
    };
    if Store::try_global(cx).is_none() {
        return text.to_string();
    }
    let team = team_slug_by_id(team_id, cx);
    let world = StoreWorld { team_id: team_id.to_string(), resolver: None, fallback: true, cx };
    domain::inline_refs::inline_app_urls(text, &link_origin(cx), team.as_deref(), &world)
}

/// #EXP-2742: a surface's team id: `team_id`, else the active window's team.
pub(crate) fn surface_team_id(team_id: Option<&str>, cx: &App) -> Option<String> {
    if let Some(team_id) = team_id {
        return Some(team_id.to_string());
    }
    Store::try_global(cx)?;
    let window = cx.active_window()?;
    navigation::screen_team_id(&navigation::nav_for_window_id(window.window_id(), cx)?, cx)
}

/// The slug of the surface team `team_id` (a chat teams key: its first).
pub(crate) fn chip_team_slug(team_id: &str, cx: &App) -> Option<String> {
    team_slug_by_id(team_id, cx)
}

/// The instance origin, no trailing slash; empty when signed out.
pub(crate) fn link_origin(cx: &App) -> String {
    let origin = crate::queries::instance_origin(cx);
    origin.as_deref().unwrap_or("").trim_end_matches('/').to_string()
}

fn active_team_slug(window: &Window, cx: &App) -> Option<String> {
    Store::try_global(cx)?;
    let nav = navigation::nav_for_window_id(window.window_handle().window_id(), cx)?;
    team_slug_by_id(&navigation::screen_team_id(&nav, cx)?, cx)
}

fn team_slug_by_id(team_id: &str, cx: &App) -> Option<String> {
    let store = Store::try_global(cx)?;
    let teams = store.collections().teams.read(cx);
    // #EXP-2079 (`assistant.chatTeams` (7)): a chat teams key resolves a
    // team-less target against its first team.
    teams.get(domain::agent_settings::chat_teams_first(team_id))?.slug.clone().filter(|slug| !slug.is_empty())
}

/// The synced team a link's slug names (case-insensitive).
fn team_id_by_slug(team_slug: &str, cx: &App) -> Option<String> {
    let store = Store::try_global(cx)?;
    let teams = store.collections().teams.read(cx);
    // #EXP-2516 (app-link.json `teamSlugCases`): a renamed team's old links
    // still open; a team holding the slug now wins.
    let teams: Vec<_> = teams.iter().map(|team| (team.id.as_str(), team.slug.as_deref(), team.previous_slugs.as_slice())).collect();
    link_team_id(team_slug, &teams)
}

/// `(issue id, board id)` of a synced issue of `team_id`; #EXP-2767: an
/// identifier under a board's previous prefix names it too.
fn issue_by_identifier(team_id: &str, identifier: &str, cx: &App) -> Option<(String, String)> {
    issue_by_exact_identifier(team_id, identifier, cx)
        .or_else(|| aliased_identifier(team_id, identifier, cx).and_then(|current| issue_by_exact_identifier(team_id, &current, cx)))
}

fn issue_by_exact_identifier(team_id: &str, identifier: &str, cx: &App) -> Option<(String, String)> {
    let store = Store::try_global(cx)?;
    // #EXP-2079 (`assistant.chatTeams` (1)): over a chat teams key, the
    // first team's issue wins a clash.
    let boards = store.collections().boards.read(cx);
    store
        .collections()
        .issue_refs_in_team(team_id, cx)
        .into_iter()
        .filter(|issue| issue.identifier.eq_ignore_ascii_case(identifier))
        .min_by_key(|issue| {
            boards.get(&issue.board_id).and_then(|board| domain::agent_settings::chat_teams_rank(team_id, &board.team_id))
        })
        .map(|issue| (issue.id.clone(), issue.board_id.clone()))
}

/// #EXP-2270: `(issue id, board id, team id)` of the synced issue a move
/// retired the link's identifier for.
fn moved_issue(link: &AppLink, team_id: Option<&str>, cx: &App) -> Option<(String, String, String)> {
    let (AppLink::Issue { team_slug, identifier, .. } | AppLink::IssueRef { team_slug, identifier }) = link else {
        return None;
    };
    let collections = Store::try_global(cx)?.collections();
    let issues = collections.issues.read(cx);
    let boards = collections.boards.read(cx);
    let events = collections.issue_events.read(cx);
    let visible = |issue_id: &str| issues.get(issue_id).is_some_and(|issue| boards.get(&issue.board_id).is_some());
    let id = domain::issue_move::moved_issue_id(
        team_slug,
        team_id,
        identifier,
        events.iter().filter(|event| visible(&event.issue_id)),
    )?;
    let board = boards.get(&issues.get(&id)?.board_id)?;
    Some((id, board.id.clone(), board.team_id.clone()))
}

fn board_by_slug(team_id: &str, board_slug: &str, cx: &App) -> Option<String> {
    let store = Store::try_global(cx)?;
    let boards = store.collections().boards.read(cx);
    let found = boards
        .iter()
        .find(|board| {
            board.team_id == team_id
                && board.slug.as_deref().is_some_and(|slug| slug.eq_ignore_ascii_case(board_slug))
        })
        .map(|board| board.id.clone());
    // #EXP-2767 (renames.json `boardSlugCases`): a slug the board went by.
    found.or_else(|| {
        boards
            .iter()
            .find(|board| board.team_id == team_id && board.previous_slugs.iter().any(|old| old == board_slug))
            .map(|board| board.id.clone())
    })
}

/// #EXP-2767: `(prefix, previous prefixes)` of the boards of `team_id`'s
/// scope (renames.json `current_identifier`).
fn board_prefixes_in(team_id: &str, cx: &App) -> Vec<(String, Vec<String>)> {
    let Some(store) = Store::try_global(cx) else { return Vec::new() };
    let boards = store.collections().boards.read(cx);
    boards
        .iter()
        .filter(|board| domain::agent_settings::chat_teams_has(team_id, &board.team_id))
        .filter_map(|board| Some((board.prefix.clone()?, board.previous_prefixes.clone())))
        .collect()
}

/// An identifier under a previous board prefix as it reads today, `None`
/// when it is no alias.
fn aliased_identifier(team_id: &str, identifier: &str, cx: &App) -> Option<String> {
    let prefixes = board_prefixes_in(team_id, cx);
    if prefixes.iter().all(|(_, previous)| previous.is_empty()) {
        return None;
    }
    let boards: Vec<(&str, &[String])> = prefixes.iter().map(|(prefix, previous)| (prefix.as_str(), previous.as_slice())).collect();
    let current = domain::renames::current_identifier(identifier, &boards);
    (current != identifier.to_uppercase()).then_some(current)
}

/// An in-app href as an absolute URL, for the browser: the shorthand
/// expanded, a path against the origin, an absolute URL as written.
fn absolute_url(href: &str, team: Option<&str>, origin: &str) -> Option<String> {
    let href = href.trim();
    let path = if href.starts_with('~') {
        expand_team_link(href, team)?
    } else if href.starts_with('/') {
        href.to_string()
    } else {
        return Some(href.to_string());
    };
    (!origin.is_empty()).then(|| format!("{origin}{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://app.exponential.at";

    #[test]
    fn the_browser_gets_an_absolute_url() {
        assert_eq!(
            absolute_url("/t/acme/settings/billing?x=1", None, ORIGIN).as_deref(),
            Some("https://app.exponential.at/t/acme/settings/billing?x=1")
        );
        assert_eq!(
            absolute_url(" ~/settings/billing ", Some("my team"), ORIGIN).as_deref(),
            Some("https://app.exponential.at/t/my%20team/settings/billing")
        );
        assert_eq!(
            absolute_url("https://app.exponential.at/admin", None, ORIGIN).as_deref(),
            Some("https://app.exponential.at/admin")
        );
        assert_eq!(absolute_url("/admin", None, ""), None);
    }

    #[test]
    fn settings_links_name_their_section() {
        use crate::settings::section_for_link;
        assert_eq!(section_for_link("members"), Some(SettingsSection::Members));
        assert_eq!(section_for_link("labels"), Some(SettingsSection::Labels));
        assert_eq!(section_for_link("security"), Some(SettingsSection::ApiKeys));
        assert_eq!(section_for_link("agents"), Some(SettingsSection::Agents));
        assert_eq!(section_for_link("assistant"), Some(SettingsSection::Voice));
        assert_eq!(section_for_link("billing"), None);
        assert_eq!(section_for_link("import"), None);
    }
}
