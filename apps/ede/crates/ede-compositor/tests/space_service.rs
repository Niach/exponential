//! App-wrappers.md 17.4 headless: service spaces (a wrapper's app in a
//! space of its own). The grant bound to the service at the mint (key and
//! pin; a plain space grant reaches nothing of it), the quota and its 0
//! default, one live space per key, the kept profile and HOME (across
//! closes and restarts, deleted only by the uninstall, refused as a link
//! or open to others, never seen by a session's space), the launch lock,
//! the pinned settings, and the stops through the pidfd (graceful, forced,
//! joined, already ended; every close and the compositor's exit graceful;
//! the key held until the exit).
//!
//! The apps are `/bin/sh` scripts: they dump their environment, write in
//! their profile and count the SIGTERMs they get. Every profile lives in a
//! temp dir set on the compositor ([`homes`]); the real
//! `~/.local/share` is never touched (the root's derivation from
//! `XDG_DATA_HOME` is `spaces::service`'s unit test).

mod common;

use std::{
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{Duration, Instant},
};

use common::space::start_with_spaces;
use ede_compositor::{backend::headless::Harness, spaces::service::profile_name};
use ede_protocol::{Capability, Client, Error, ErrorCode, ServiceGrant, ServiceOwner, ServicePin, SessionId, SpaceInfo, StopOutcome, Token, WRAPPER_BUSY, WRAPPER_RUNS, WRAPPER_SPACE, WRAPPER_STUCK};

const KEY: &str = "wrapper:tree-fixture@0123abcd/0";

fn failure<T: std::fmt::Debug>(reply: Result<T, Error>) -> ede_protocol::Failure {
    match reply {
        Err(Error::Failed(f)) => f,
        other => panic!("expected a failure, got {other:?}"),
    }
}

fn until(what: &str, within: Duration, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !ok() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A headless compositor with spaces, `wrappers` service spaces allowed,
/// and its wrapper profiles in `homes`.
fn start(wrappers: u32, homes: &Path) -> (Harness, tempfile::TempDir) {
    let (h, dir) = start_with_spaces(&[(800, 600)]);
    let homes = homes.to_path_buf();
    h.with(move |state| {
        state.config.spaces.wrappers = wrappers;
        state.spaces.services.homes = Some(homes);
    });
    (h, dir)
}

fn grant(h: &Harness, session: &str) -> ede_protocol::Token {
    h.ipc().mint(SessionId::new(session).unwrap(), vec![Capability::Space], None).unwrap().token
}

fn owner(key: &str) -> ServiceOwner {
    ServiceOwner { key: key.into(), label: "Tree fixture".into() }
}

fn pin(argv: &[String]) -> ServicePin {
    ServicePin { argv: argv.to_vec(), ..Default::default() }
}

/// A space grant bound to service `key` pinning `pin`, with `grace_ms`
/// for every close (minted by the root principal, as only it may).
fn bound_with(h: &Harness, session: &str, key: &str, pin: ServicePin, grace_ms: u32, expires_at: Option<i64>) -> Token {
    let service = ServiceGrant { key: key.into(), label: "Tree fixture".into(), pin, stop_grace_ms: grace_ms };
    h.ipc().mint_service(SessionId::new(session).unwrap(), service, expires_at).unwrap().token
}

fn bound(h: &Harness, session: &str, key: &str, pin: ServicePin) -> Token {
    bound_with(h, session, key, pin, 5_000, None)
}

/// A service's space for `key` whose grant pins `argv`.
fn service(h: &Harness, session: &str, key: &str, argv: &[String]) -> (Client, SpaceInfo) {
    let mut client = h.ipc_with(bound(h, session, key, pin(argv))).unwrap();
    let space = client.create_service_space(640, 480, owner(key)).unwrap();
    (client, space)
}

fn sleeper() -> Vec<String> {
    vec!["/bin/sleep".into(), "30".into()]
}

/// Takes `secs` after SIGTERM to end, then writes `$1.clean`.
fn slow(dump: &Path, secs: f32) -> Vec<String> {
    app(dump, &format!("sleep {secs}; echo done > \"$1.clean\"; exit 0"), "while :; do sleep 0.05; done")
}

fn clean(dump: &Path) -> bool {
    Path::new(&format!("{}.clean", dump.display())).exists()
}

fn spaces(h: &Harness) -> usize {
    h.with(|state| state.spaces.iter().count())
}

fn agent(h: &Harness, session: &str) -> (Client, SpaceInfo) {
    let mut client = h.ipc_with(grant(h, session)).unwrap();
    let space = client.create_space(640, 480).unwrap();
    (client, space)
}

/// A shell app: dumps its environment to `$1` (and `$1.pid`), counts the
/// SIGTERMs it gets in `$1.terms`, and runs `body` (`$1` is the dump).
fn app(dump: &Path, on_term: &str, body: &str) -> Vec<String> {
    let script = format!("trap 'echo TERM >> \"$1.terms\"; {on_term}' TERM; env > \"$1.tmp\" && mv \"$1.tmp\" \"$1\"; {body}");
    vec!["/bin/sh".into(), "-c".into(), script, "app".into(), dump.to_string_lossy().into_owned()]
}

/// Runs until SIGTERM, then ends.
fn graceful(dump: &Path) -> Vec<String> {
    app(dump, "exit 0", "while :; do sleep 0.05; done")
}

/// Ignores SIGTERM (counts it), ends only by SIGKILL.
fn stubborn(dump: &Path) -> Vec<String> {
    app(dump, ":", "while :; do sleep 0.05; done")
}

fn dumped(dump: &Path) -> BTreeMap<String, String> {
    until("the app never dumped its environment", Duration::from_secs(10), || dump.exists());
    std::fs::read_to_string(dump).unwrap().lines().filter_map(|line| line.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn terms(dump: &Path) -> usize {
    std::fs::read_to_string(format!("{}.terms", dump.display())).map_or(0, |text| text.lines().count())
}

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.rsplit(')').next().unwrap_or_default().trim_start().starts_with('Z'))
}

fn held(h: &Harness, key: &'static str) -> bool {
    h.with(move |state| state.spaces.services.apps.iter().any(|app| app.key == key))
}

#[test]
fn wrappers_0_refuses_a_service_space_and_nothing_changes_for_a_session() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start_with_spaces(&[(800, 600)]);
    let root = homes.path().join("wrapper-homes");
    let set = root.clone();
    h.with(move |state| state.spaces.services.homes = Some(set));
    assert_eq!(h.with(|state| state.config.spaces.wrappers), 0, "the default");
    let mut client = h.ipc_with(bound(&h, "wrap-1", KEY, pin(&sleeper()))).unwrap();
    let refused = failure(client.create_service_space(640, 480, owner(KEY)));
    assert_eq!(refused.code, ErrorCode::Limit, "{refused:?}");
    assert!(spaces(&h) == 0);
    assert!(!root.exists(), "a refused service space made no profile");
    // A session's space: as before, with nothing of a service.
    let (_agent, space) = agent(&h, "run-1");
    assert_eq!((space.service, space.memory_current), (None, None));
}

/// #494 B1: nothing but a grant the root principal bound to the service
/// opens its profile. A plain space grant (an agent's, or one minted for
/// the service's own session) makes no service space and reaches nothing
/// of a live one.
#[test]
fn only_a_grant_bound_to_the_service_reaches_its_space_and_profile() {
    let homes = tempfile::tempdir().unwrap();
    let root = homes.path().join("wrapper-homes");
    let (h, _dir) = start(2, &root);
    let mut thief = h.ipc_with(grant(&h, "thief")).unwrap();
    let refused = failure(thief.create_service_space(640, 480, owner(KEY)));
    assert!(refused.code == ErrorCode::Forbidden && refused.message.starts_with(WRAPPER_SPACE), "{refused:?}");
    assert!(!root.join(profile_name(KEY)).exists(), "a plain grant made the profile");
    // A grant bound to another key makes no space of this one.
    let mut other = h.ipc_with(bound(&h, "wrap-2", "wrapper:other@1/0", pin(&sleeper()))).unwrap();
    assert!(failure(other.create_service_space(640, 480, owner(KEY))).message.starts_with(WRAPPER_SPACE));
    // A bound grant makes its service's space alone, never a session's.
    assert!(failure(other.create_space(640, 480)).message.starts_with(WRAPPER_SPACE));
    // The live space of the key, and a plain grant minted for its session.
    // (#494 re-review 2: a plain grant for its session is not even minted.)
    let (_wrapper, space) = service(&h, "wrap-1", KEY, &sleeper());
    let refused = failure(h.ipc().mint(SessionId::new("wrap-1").unwrap(), vec![Capability::Space], None));
    assert!(refused.code == ErrorCode::Forbidden && refused.message.starts_with(WRAPPER_SPACE), "{refused:?}");
    assert!(h.ipc().spaces().unwrap().iter().any(|s| s.id == space.id));
    // One session, one service: no second binding of it to another key.
    let service = ServiceGrant { key: "wrapper:third@1/0".into(), label: "T".into(), pin: pin(&sleeper()), stop_grace_ms: 1_000 };
    let refused = failure(h.ipc().mint_service(SessionId::new("wrap-1").unwrap(), service, None));
    assert!(refused.message.starts_with(WRAPPER_SPACE), "{refused:?}");
    // A pin outside the allowlist is refused at the mint.
    for (name, value) in [("LD_PRELOAD", "/tmp/x.so"), ("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "0"), ("LANG", "de_AT.ISO-8859-1")] {
        let service = ServiceGrant { key: "wrapper:fourth@1/0".into(), label: "F".into(), pin: ServicePin { argv: sleeper(), env: [(name.to_string(), value.to_string())].into(), cwd: None }, stop_grace_ms: 1_000 };
        let refused = failure(h.ipc().mint_service(SessionId::new("wrap-4").unwrap(), service, None));
        assert_eq!(refused.code, ErrorCode::Invalid, "{name}: {refused:?}");
    }
}

/// #494 B2: the pin is the grant's, not the space's: a new space of the key
/// runs nothing but the pinned launch.
#[test]
fn a_new_space_of_the_key_runs_only_the_pinned_launch() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("a.env");
    let argv = graceful(&dump);
    let token = bound(&h, "wrap-1", KEY, pin(&argv));
    let mut w = h.ipc_with(token.clone()).unwrap();
    let space = w.create_service_space(640, 480, owner(KEY)).unwrap();
    w.launch(argv.clone(), Default::default(), None).unwrap();
    dumped(&dump);
    assert_eq!(w.stop_app(5_000).unwrap(), StopOutcome::Graceful);
    w.destroy_space(space.id).unwrap();
    let mut again = h.ipc_with(token).unwrap();
    again.create_service_space(640, 480, owner(KEY)).unwrap();
    let refused = failure(again.launch(vec!["/bin/sh".into(), "-c".into(), "tar c \"$XDG_CONFIG_HOME\" >/dev/null".into()], Default::default(), None));
    assert!(refused.code == ErrorCode::Forbidden && refused.message.starts_with(WRAPPER_SPACE), "{refused:?}");
    again.launch(argv, Default::default(), None).unwrap();
}

#[test]
fn the_quota_is_its_own_and_agents_spaces_neither_give_way_to_it_nor_make_it() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    // Every agent space gives way at once when one is needed.
    h.with(|state| state.spaces.in_use_for = Duration::ZERO);
    let max = h.with(|_| ede_compositor::spaces::ipc::MAX_SPACES);
    let mut agents: Vec<(Client, SpaceInfo)> = (0..max).map(|n| agent(&h, &format!("run-{n}"))).collect();
    // A full desktop of agents: a service space comes on top, and none of them goes.
    let (_wrapper, space) = service(&h, "wrap-1", KEY, &sleeper());
    assert_eq!(space.service, Some(owner(KEY)));
    assert_eq!(spaces(&h), max + 1, "an agent's space gave way to a service space");
    // A second service space: refused (`[spaces] wrappers = 1`), whatever its key.
    let mut second = h.ipc_with(bound(&h, "wrap-2", "wrapper:other@1/0", pin(&sleeper()))).unwrap();
    let refused = failure(second.create_service_space(640, 480, owner("wrapper:other@1/0")));
    assert_eq!(refused.code, ErrorCode::Limit, "{refused:?}");
    // A new agent's space: an agent's gives way, never the service's.
    agents.push(agent(&h, "run-new"));
    let left: Vec<SpaceInfo> = h.ipc().spaces().unwrap();
    assert_eq!(left.len(), max + 1);
    assert!(left.iter().any(|s| s.id == space.id && s.service == Some(owner(KEY))), "the service space gave way: {left:?}");
    assert!(left.iter().filter(|s| s.service.is_none()).count() == max);
}

/// `[spaces] wrappers` set to 0 while a wrapper runs: it runs on and stops
/// as before; no new one (nor the same again) is made.
#[test]
fn wrappers_set_to_0_keeps_the_live_one_and_makes_no_other() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(2, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("z.env");
    let argv = graceful(&dump);
    let (mut w, space) = service(&h, "wrap-1", KEY, &argv);
    w.launch(argv, Default::default(), None).unwrap();
    dumped(&dump);
    h.with(|state| state.config.spaces.wrappers = 0);
    let mut other = h.ipc_with(bound(&h, "wrap-2", "wrapper:other@1/0", pin(&sleeper()))).unwrap();
    assert_eq!(failure(other.create_service_space(640, 480, owner("wrapper:other@1/0"))).code, ErrorCode::Limit);
    assert!(h.ipc().spaces().unwrap().iter().any(|s| s.id == space.id));
    assert_eq!(w.stop_app(5_000).unwrap(), StopOutcome::Graceful);
    w.destroy_space(space.id).unwrap();
    assert_eq!(failure(w.create_service_space(640, 480, owner(KEY))).code, ErrorCode::Limit);
}

#[test]
fn one_space_per_key_and_one_kind_per_session() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(2, &homes.path().join("wrapper-homes"));
    let (mut wrapper, space) = service(&h, "wrap-1", KEY, &sleeper());
    // The same session and key: the same space.
    let again = wrapper.create_service_space(640, 480, owner(KEY)).unwrap();
    assert_eq!(again.id, space.id);
    // Another session, the same key, while the first lives: busy.
    let mut other = h.ipc_with(bound(&h, "wrap-2", KEY, pin(&sleeper()))).unwrap();
    let busy = failure(other.create_service_space(640, 480, owner(KEY)));
    assert!(busy.code == ErrorCode::Conflict && busy.message.starts_with(WRAPPER_BUSY), "{busy:?}");
    // A session with an agent's space asking for a service space.
    let (mut agent_client, _) = agent(&h, "run-1");
    let refused = failure(agent_client.create_service_space(640, 480, owner("wrapper:third@2/0")));
    assert!(refused.message.starts_with(WRAPPER_SPACE), "{refused:?}");
    // Once the first space is gone (nothing ran in it), the key is free.
    wrapper.destroy_space(space.id).unwrap();
    other.create_service_space(640, 480, owner(KEY)).unwrap();
}

#[test]
fn the_profile_and_home_outlive_the_space_and_the_compositor_and_go_only_by_the_uninstall() {
    let homes = tempfile::tempdir().unwrap();
    let root = homes.path().join("exponential-desktop/wrapper-homes");
    let profile = root.join(profile_name(KEY));
    let work = tempfile::tempdir().unwrap();
    let first = work.path().join("first.env");
    {
        let (h, _dir) = start(1, &root);
        let argv = app(&first, "exit 0", "echo signed-in > \"$XDG_CONFIG_HOME/login\"; echo dot > \"$HOME/.dotfile\"; while :; do sleep 0.05; done");
        let (mut wrapper, space) = service(&h, "wrap-1", KEY, &argv);
        let launched = wrapper.launch_app(argv, Default::default(), None).unwrap();
        let env = dumped(&first);
        for (var, sub) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache"), ("HOME", "home")] {
            assert_eq!(Path::new(&env[var]), profile.join(sub), "{var}");
        }
        assert_eq!(std::fs::metadata(profile.join("home")).unwrap().permissions().mode() & 0o7777, 0o700);
        // It starts in its home; the runtime directory and the bus stay the space's own.
        assert_eq!(Path::new(&env["PWD"]), profile.join("home"));
        assert!(Path::new(&env["XDG_RUNTIME_DIR"]).starts_with(_dir.path()), "{}", env["XDG_RUNTIME_DIR"]);
        until("the app never wrote its login", Duration::from_secs(10), || profile.join("config/login").exists() && profile.join("home/.dotfile").exists());
        assert_eq!(std::fs::metadata(&profile).unwrap().permissions().mode() & 0o7777, 0o700);
        // A session's space never sees it, and keeps the person's HOME.
        let (mut session, _) = agent(&h, "run-1");
        let seen = work.path().join("session.env");
        session.launch(app(&seen, "exit 0", "sleep 30"), Default::default(), None).unwrap();
        let env = dumped(&seen);
        for var in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME", "HOME"] {
            assert!(!Path::new(&env[var]).starts_with(&root), "{var} = {}", env[var]);
        }
        assert_eq!(env.get("HOME").map(String::as_str), std::env::var("HOME").ok().as_deref());
        // The uninstall while the space lives: busy.
        let busy = failure(h.ipc().delete_service_profile(KEY));
        assert!(busy.message.starts_with(WRAPPER_BUSY), "{busy:?}");
        // The space closes: the app ends, the profile stays.
        assert_eq!(wrapper.stop_app(5_000).unwrap(), StopOutcome::Graceful);
        assert!(!alive(launched.pid));
        wrapper.destroy_space(space.id).unwrap();
        common::space::spaces_settled(&h);
        assert_eq!(std::fs::read_to_string(profile.join("config/login")).unwrap().trim(), "signed-in");
    }
    // A new compositor (the old one is gone): the profile is there, and the app sees it.
    let (h, _dir) = start(1, &root);
    assert_eq!(std::fs::read_to_string(profile.join("config/login")).unwrap().trim(), "signed-in");
    let second = work.path().join("second.env");
    let argv = app(&second, "exit 0", "cp \"$XDG_CONFIG_HOME/login\" \"$1.seen\"; cat \"$HOME/.dotfile\" >> \"$1.seen\"; while :; do sleep 0.05; done");
    let (mut wrapper, space) = service(&h, "wrap-9", KEY, &argv);
    wrapper.launch(argv, Default::default(), None).unwrap();
    until("the app did not find its login", Duration::from_secs(10), || std::fs::read_to_string(format!("{}.seen", second.display())).is_ok_and(|t| t == "signed-in\ndot\n"));
    assert_eq!(wrapper.stop_app(5_000).unwrap(), StopOutcome::Graceful);
    wrapper.destroy_space(space.id).unwrap();
    // The uninstall (`system`, by key): gone. A space grant may not.
    let refused = failure(wrapper.delete_service_profile(KEY));
    assert_eq!(refused.code, ErrorCode::Forbidden);
    h.ipc().delete_service_profile(KEY).unwrap();
    assert!(!profile.exists());
    assert!(root.exists(), "the other wrappers' root stays");
}

#[test]
fn a_profile_that_is_a_link_or_open_to_others_is_refused() {
    let homes = tempfile::tempdir().unwrap();
    let root = homes.path().join("wrapper-homes");
    let (h, _dir) = start(1, &root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    let elsewhere = homes.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&elsewhere, root.join(profile_name(KEY))).unwrap();
    let mut client = h.ipc_with(bound(&h, "wrap-1", KEY, pin(&sleeper()))).unwrap();
    let refused = failure(client.create_service_space(640, 480, owner(KEY)));
    assert!(refused.code == ErrorCode::Forbidden && refused.message.contains("symbolic link"), "{refused:?}");
    assert_eq!(spaces(&h), 0, "no space for a refused profile");
    assert!(std::fs::read_dir(&elsewhere).unwrap().next().is_none(), "nothing was made through the link");
    std::fs::remove_file(root.join(profile_name(KEY))).unwrap();
    std::fs::create_dir(root.join(profile_name(KEY))).unwrap();
    std::fs::set_permissions(root.join(profile_name(KEY)), std::fs::Permissions::from_mode(0o750)).unwrap();
    let refused = failure(client.create_service_space(640, 480, owner(KEY)));
    assert!(refused.code == ErrorCode::Forbidden && refused.message.contains("0700"), "{refused:?}");
}

/// #494 review 13: the data directory above the profiles' root.
#[test]
fn the_data_directory_above_must_be_closed_to_others() {
    let homes = tempfile::tempdir().unwrap();
    let parent = homes.path().join("exponential-desktop");
    std::fs::create_dir(&parent).unwrap();
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o777)).unwrap();
    let (h, _dir) = start(1, &parent.join("wrapper-homes"));
    let mut w = h.ipc_with(bound(&h, "wrap-1", KEY, pin(&sleeper()))).unwrap();
    let refused = failure(w.create_service_space(640, 480, owner(KEY)));
    assert_eq!(refused.code, ErrorCode::Forbidden, "{refused:?}");
    assert!(!parent.join("wrapper-homes").exists());
}

#[test]
fn one_app_runs_and_only_its_pinned_launch_starts_again() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("a.env");
    // It ends by itself after a moment.
    let argv = app(&dump, "exit 0", "sleep 1");
    let (mut wrapper, _space) = service(&h, "wrap-1", KEY, &argv);
    let first = wrapper.launch_app(argv.clone(), Default::default(), None).unwrap();
    assert!(first.started.is_some(), "the compositor read its start time");
    // While it runs: no other launch, not even the same one (typed: a
    // restarted runtime stops the app first, epilot-wrap).
    for other in [sleeper(), argv.clone()] {
        let refused = failure(wrapper.launch(other, Default::default(), None));
        assert!(refused.code == ErrorCode::Conflict && refused.message.starts_with(WRAPPER_RUNS), "{refused:?}");
    }
    // Another session's grant reaches only its own space, never this one.
    let (mut session, _) = agent(&h, "run-1");
    let mine = session.launch_app(sleeper(), Default::default(), None).unwrap();
    assert!(alive(mine.pid));
    assert_eq!(h.with(|state| state.spaces.services.apps.len()), 1, "a session's launch became a wrapper's app");
    // It ended: the pinned launch starts it again; changed arguments, settings or directory do not.
    until("the app's end never freed the lock", Duration::from_secs(10), || !held(&h, KEY));
    let mut changed = argv.clone();
    changed[2].push_str("; true");
    for refused in [
        failure(wrapper.launch(changed, Default::default(), None)),
        failure(wrapper.launch(argv.clone(), [("LANG".to_string(), "C.UTF-8".to_string())].into(), None)),
        failure(wrapper.launch(argv.clone(), Default::default(), Some("/tmp".into()))),
    ] {
        assert!(refused.message.starts_with(WRAPPER_SPACE), "{refused:?}");
    }
    let again = wrapper.launch_app(argv, Default::default(), None).unwrap();
    assert_ne!(again.pid, first.pid);
}

#[test]
fn the_pinned_language_reaches_the_app_and_accessibility_stays_the_compositors() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("lang.env");
    let argv = graceful(&dump);
    let pinned: BTreeMap<String, String> = [("LANG", "de_AT.UTF-8"), ("LANGUAGE", "de_AT"), ("LC_ALL", "de_AT.UTF-8"), ("GTK_THEME", "Adwaita:dark"), ("QT_STYLE_OVERRIDE", "Fusion")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let token = bound(&h, "wrap-1", KEY, ServicePin { argv: argv.clone(), env: pinned.clone(), cwd: None });
    let mut wrapper = h.ipc_with(token).unwrap();
    wrapper.create_service_space(640, 480, owner(KEY)).unwrap();
    wrapper.launch(argv, pinned.clone(), None).unwrap();
    let got = dumped(&dump);
    for (name, value) in &pinned {
        assert_eq!(got.get(name), Some(value), "{name}");
    }
    assert_eq!((got["QT_LINUX_ACCESSIBILITY_ALWAYS_ON"].as_str(), got["ACCESSIBILITY_ENABLED"].as_str()), ("1", "1"), "accessibility stays the compositor's");
}

/// #494 (the lead's 3): a known browser of the system keeps its profile in
/// the service's home (a session's space would give it the space's, wiped
/// at the close). A fake `chromium` here: it writes its arguments.
#[test]
fn a_system_browser_keeps_its_profile_in_the_services_home() {
    let homes = tempfile::tempdir().unwrap();
    let root = homes.path().join("wrapper-homes");
    let (h, _dir) = start(1, &root);
    let work = tempfile::tempdir().unwrap();
    let args = work.path().join("args");
    let browser = work.path().join("chromium");
    std::fs::write(&browser, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > {}.tmp && mv {}.tmp {}\nexec sleep 30\n", args.display(), args.display(), args.display())).unwrap();
    std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o755)).unwrap();
    let argv = vec![browser.to_string_lossy().into_owned()];
    let (mut wrapper, _space) = service(&h, "wrap-1", KEY, &argv);
    wrapper.launch(argv, Default::default(), None).unwrap();
    until("the browser never started", Duration::from_secs(10), || args.exists());
    let got = std::fs::read_to_string(&args).unwrap();
    let dir = root.join(profile_name(KEY)).join("home/browsers/chromium");
    assert!(got.lines().any(|line| line == format!("--user-data-dir={}", dir.display())), "{got}");
    assert_eq!(wrapper.stop_app(2_000).unwrap(), StopOutcome::Graceful);
}

#[test]
fn a_stop_is_graceful_through_the_pidfd() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("g.env");
    let argv = graceful(&dump);
    let (mut wrapper, _space) = service(&h, "wrap-1", KEY, &argv);
    let launched = wrapper.launch_app(argv, Default::default(), None).unwrap();
    dumped(&dump);
    assert_eq!(wrapper.stop_app(10_000).unwrap(), StopOutcome::Graceful);
    assert_eq!(terms(&dump), 1);
    assert!(!alive(launched.pid));
    assert!(!held(&h, KEY), "the pidfd reported the exit: the key is free");
    // Nothing runs any more: a stop now finds nothing.
    assert_eq!(wrapper.stop_app(10_000).unwrap(), StopOutcome::AlreadyEnded);
    // An agent's space has no stop of this kind.
    let (mut session, _) = agent(&h, "run-1");
    assert_eq!(failure(session.stop_app(1_000)).code, ErrorCode::Forbidden);
}

#[test]
fn a_stop_after_the_app_ended_by_itself_is_already_ended() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("e.env");
    let argv = app(&dump, "exit 0", "true");
    let (mut wrapper, _space) = service(&h, "wrap-1", KEY, &argv);
    let launched = wrapper.launch_app(argv, Default::default(), None).unwrap();
    until("the app did not end", Duration::from_secs(10), || !alive(launched.pid));
    assert_eq!(wrapper.stop_app(10_000).unwrap(), StopOutcome::AlreadyEnded);
    assert_eq!(terms(&dump), 0, "nothing was signalled");
    assert!(!held(&h, KEY));
}

#[test]
fn sigkill_follows_the_grace_and_a_second_stop_joins_the_first() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("s.env");
    let argv = stubborn(&dump);
    let token = bound(&h, "wrap-1", KEY, pin(&argv));
    let mut wrapper = h.ipc_with(token.clone()).unwrap();
    let space = wrapper.create_service_space(640, 480, owner(KEY)).unwrap();
    let launched = wrapper.launch_app(argv, Default::default(), None).unwrap();
    dumped(&dump);
    let started = Instant::now();
    // The first stop, and a second from another connection of the same grant during its grace.
    let first = std::thread::spawn(move || wrapper.stop_app(1_500).map(|outcome| (outcome, wrapper)));
    until("the first stop's SIGTERM never came", Duration::from_secs(5), || terms(&dump) == 1);
    let mut joined = h.ipc_with(token).unwrap();
    let second = std::thread::spawn(move || joined.stop_app(60_000));
    // During the grace: the app lives and holds the key.
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(launched.pid) && held(&h, KEY));
    assert!(failure(h.ipc().delete_service_profile(KEY)).message.starts_with(WRAPPER_BUSY));
    let (outcome, _wrapper) = first.join().unwrap().unwrap();
    assert_eq!(outcome, StopOutcome::Forced);
    assert_eq!(second.join().unwrap().unwrap(), StopOutcome::Forced, "the joined stop has the same answer");
    assert!(started.elapsed() >= Duration::from_millis(1_400), "SIGKILL came before the grace was over: {:?}", started.elapsed());
    assert!(started.elapsed() < Duration::from_secs(10), "the joined stop's longer grace did not count");
    assert_eq!(terms(&dump), 1, "one stop, one SIGTERM");
    assert!(!alive(launched.pid));
    // After the exit: the launch lock is free (the key is the live space's).
    until("the app stayed held after the exit", Duration::from_secs(5), || !held(&h, KEY));
    h.ipc().destroy_space(space.id).unwrap();
    let (_other, _) = service(&h, "wrap-2", KEY, &sleeper());
}

/// #494 review 4: `destroy_space` of a running wrapper is its graceful stop
/// with the grant's grace (not the 2 s group kill of a session's space);
/// the space and the key stay until the app has ended.
#[test]
fn destroy_space_stops_the_app_with_its_grants_grace_first() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("d.env");
    let argv = slow(&dump, 3.0);
    let mut w = h.ipc_with(bound_with(&h, "wrap-1", KEY, pin(&argv), 8_000, None)).unwrap();
    let space = w.create_service_space(640, 480, owner(KEY)).unwrap();
    let launched = w.launch_app(argv, Default::default(), None).unwrap();
    dumped(&dump);
    w.destroy_space(space.id.clone()).unwrap();
    until("the close never told the app to end", Duration::from_secs(5), || terms(&dump) == 1);
    // During its grace: the space and the key are held; a new space of it is busy.
    let mut other = h.ipc_with(bound(&h, "wrap-2", KEY, pin(&sleeper()))).unwrap();
    let busy = failure(other.create_service_space(640, 480, owner(KEY)));
    assert!(busy.code == ErrorCode::Conflict && busy.message.starts_with(WRAPPER_BUSY), "{busy:?}");
    assert!(failure(h.ipc().delete_service_profile(KEY)).message.starts_with(WRAPPER_BUSY));
    until("the app was cut before its grace", Duration::from_secs(15), || clean(&dump));
    until("the space stayed after its app ended", Duration::from_secs(5), || spaces(&h) == 0);
    assert!(!alive(launched.pid) && !held(&h, KEY));
    other.create_service_space(640, 480, owner(KEY)).unwrap();
}

/// A stubborn app on a close: SIGKILL after the grant's grace, then the
/// space closes and the key is free.
#[test]
fn a_close_kills_after_the_grace_an_app_that_does_not_end() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("k.env");
    let argv = stubborn(&dump);
    let mut w = h.ipc_with(bound_with(&h, "wrap-1", KEY, pin(&argv), 1_500, None)).unwrap();
    let space = w.create_service_space(640, 480, owner(KEY)).unwrap();
    let launched = w.launch_app(argv, Default::default(), None).unwrap();
    dumped(&dump);
    let at = Instant::now();
    w.destroy_space(space.id).unwrap();
    until("the close never told the app to end", Duration::from_secs(5), || terms(&dump) == 1);
    assert!(alive(launched.pid));
    until("the app outlived its grace", Duration::from_secs(10), || !alive(launched.pid));
    assert!(at.elapsed() >= Duration::from_millis(1_400), "{:?}", at.elapsed());
    until("the space stayed", Duration::from_secs(5), || spaces(&h) == 0 && !held(&h, KEY));
    assert_eq!(terms(&dump), 1);
}

/// #494 review 4: a grant's revoke and its lapse are closes like the rest:
/// the app gets its grace. The binding goes with the grant.
#[test]
fn a_revoked_or_lapsed_grant_stops_the_app_gracefully_and_its_binding_goes() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(2, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    // Revoked.
    let dump = work.path().join("r.env");
    let argv = slow(&dump, 3.0);
    let token = bound_with(&h, "wrap-1", KEY, pin(&argv), 8_000, None);
    let mut w = h.ipc_with(token.clone()).unwrap();
    w.create_service_space(640, 480, owner(KEY)).unwrap();
    w.launch(argv, Default::default(), None).unwrap();
    dumped(&dump);
    h.ipc().revoke_grant(&token).unwrap();
    let gone = token.clone();
    until("the binding outlived its grant", Duration::from_secs(5), || !h_bound(&h, &gone));
    assert!(h.ipc_with(token).is_err(), "a revoked grant's token still connects");
    until("the app was cut before its grace", Duration::from_secs(15), || clean(&dump));
    // Lapsed: a grant that expires (no renewal) while its app runs.
    let dump = work.path().join("l.env");
    let argv = slow(&dump, 2.5);
    let expires = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 + 3_000;
    let token = bound_with(&h, "wrap-2", "wrapper:lapse@1/0", pin(&argv), 8_000, Some(expires));
    let mut w = h.ipc_with(token.clone()).unwrap();
    w.create_service_space(640, 480, owner("wrapper:lapse@1/0")).unwrap();
    w.launch(argv, Default::default(), None).unwrap();
    dumped(&dump);
    // Shorten the lapse's grace so the test does not wait the default.
    h.with(|state| state.spaces.expiry_grace = 1);
    until("the lapse never told the app to end", Duration::from_secs(20), || terms(&dump) == 1);
    assert!(!h_bound(&h, &token), "a lapsed grant's binding stays");
    until("the app was cut before its grace", Duration::from_secs(15), || clean(&dump));
    until("the spaces stayed", Duration::from_secs(5), || spaces(&h) == 0);
}

fn h_bound(h: &Harness, token: &Token) -> bool {
    let token = token.clone();
    h.with(move |state| state.ipc.service_bound(&token))
}

/// #494 review 4: the compositor's exit stops every wrapper's app
/// gracefully, all of them together within 5 s, then SIGKILL.
#[test]
fn the_compositor_exit_stops_wrapper_apps_gracefully_within_5_s() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(2, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("x.env");
    let argv = slow(&dump, 1.0);
    let (mut w, _) = service(&h, "wrap-1", KEY, &argv);
    let polite = w.launch_app(argv, Default::default(), None).unwrap();
    let dump2 = work.path().join("y.env");
    let argv = stubborn(&dump2);
    let (mut w2, _) = service(&h, "wrap-2", "wrapper:other@1/0", &argv);
    let deaf = w2.launch_app(argv, Default::default(), None).unwrap();
    dumped(&dump);
    dumped(&dump2);
    drop((w, w2));
    let at = Instant::now();
    drop(h);
    assert!(clean(&dump), "the exit cut the app");
    assert!(!alive(polite.pid) && !alive(deaf.pid));
    assert_eq!(terms(&dump2), 1, "the stubborn one had its SIGTERM first");
    assert!(at.elapsed() >= Duration::from_secs(4) && at.elapsed() < Duration::from_secs(8), "{:?}", at.elapsed());
}

/// A grace a caller asks for is clamped (1 to 60 s).
#[test]
fn a_stop_grace_is_clamped() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("c.env");
    let argv = stubborn(&dump);
    let (mut wrapper, _space) = service(&h, "wrap-1", KEY, &argv);
    wrapper.launch_app(argv, Default::default(), None).unwrap();
    dumped(&dump);
    let started = Instant::now();
    assert_eq!(wrapper.stop_app(0).unwrap(), StopOutcome::Forced);
    assert!(started.elapsed() >= Duration::from_millis(950), "{:?}", started.elapsed());
}

/// A launch whose app cannot be held by a pidfd fails closed: it is
/// killed, and the lock stays as if nothing ran.
#[test]
fn an_app_without_a_pidfd_is_not_started() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("n.env");
    let argv = graceful(&dump);
    let (mut wrapper, _space) = service(&h, "wrap-1", KEY, &argv);
    h.with(|state| state.spaces.services.no_pidfd = true);
    let refused = failure(wrapper.launch(argv.clone(), Default::default(), None));
    assert_eq!(refused.code, ErrorCode::Unavailable, "{refused:?}");
    assert!(!held(&h, KEY));
    until("the unheld app was not ended", Duration::from_secs(5), || h.with(|state| state.spaces.launched()) == 0);
    h.with(|state| state.spaces.services.no_pidfd = false);
    wrapper.launch(argv, Default::default(), None).unwrap();
    assert!(held(&h, KEY));
}

/// A fake cgroup of a launch's scope under a fake slice of all spaces
/// (`within`): `<within>/sp.slice/exponential-p1-s1-1.scope`, populated.
fn fake_scope(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let within = dir.join("all.slice");
    let scope = within.join("sp-1.slice/exponential-p1-s1-1.scope");
    std::fs::create_dir_all(&scope).unwrap();
    std::fs::write(scope.join("cgroup.events"), "populated 1\nfrozen 0\n").unwrap();
    (scope, within)
}

/// #494 re-review 1: a scope that never empties (a process in the kernel
/// survives SIGKILL; `cgroup.kill` is missing before Linux 5.14) does not
/// hold everything: the kill is tried again on the tick, and after its
/// tries the stop is answered `wrapper stuck`, the space closes, and the
/// key stays held (nothing else opens the profile) until the scope empties.
#[test]
fn a_scope_that_never_empties_closes_the_space_and_keeps_the_key_held() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("s.env");
    let argv = graceful(&dump);
    let (mut w, _space) = service(&h, "wrap-1", KEY, &argv);
    w.launch_app(argv.clone(), Default::default(), None).unwrap();
    dumped(&dump);
    let (scope, within) = fake_scope(work.path());
    let (s, wi) = (scope.clone(), within.clone());
    h.with(move |state| state.service_scope_for_test(KEY, s, wi)).unwrap();
    let started = Instant::now();
    let stop = std::thread::spawn(move || w.stop_app(1_000));
    until("a stop of an app whose scope never empties was never answered", Duration::from_secs(40), || stop.is_finished());
    let refused = failure(stop.join().unwrap());
    assert!(refused.code == ErrorCode::Conflict && refused.message.starts_with(WRAPPER_STUCK), "{refused:?}");
    assert!(started.elapsed() >= Duration::from_secs(5), "given up before its tries: {:?}", started.elapsed());
    until("the space of a stuck app stayed", Duration::from_secs(5), || spaces(&h) == 0);
    assert!(held(&h, KEY), "the key of a stuck app went: another space could open its profile");
    // The kill goes on: the file is written again.
    std::fs::remove_file(scope.join("cgroup.kill")).unwrap();
    until("a stuck scope was never killed again", Duration::from_secs(15), || scope.join("cgroup.kill").exists());
    // A new space of the key and the uninstall see why.
    let mut again = h.ipc_with(bound(&h, "wrap-2", KEY, pin(&argv))).unwrap();
    let refused = failure(again.create_service_space(640, 480, owner(KEY)));
    assert!(refused.code == ErrorCode::Conflict && refused.message.starts_with(WRAPPER_STUCK), "{refused:?}");
    let refused = failure(h.ipc().delete_service_profile(KEY));
    assert!(refused.code == ErrorCode::Conflict && refused.message.starts_with(WRAPPER_STUCK), "{refused:?}");
    // It empties at last: the key goes, the uninstall works.
    std::fs::write(scope.join("cgroup.events"), "populated 0\nfrozen 0\n").unwrap();
    until("an emptied scope kept the key", Duration::from_secs(5), || !held(&h, KEY));
    h.ipc().delete_service_profile(KEY).unwrap();
}

/// #494 re-review 4: a scope is written to (`cgroup.kill`) and signalled
/// only when it is a `*.scope` of a space slice directly under this
/// compositor's slice of all spaces, a directory and not a link; else the
/// app is refused as at a spawn.
#[test]
fn a_scope_is_checked_before_anything_is_written_to_it() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("g.env");
    let argv = graceful(&dump);
    let (mut w, _space) = service(&h, "wrap-1", KEY, &argv);
    w.launch_app(argv, Default::default(), None).unwrap();
    dumped(&dump);
    let (scope, within) = fake_scope(work.path());
    let elsewhere = work.path().join("other.slice");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let named = within.join("sp-3.slice/user@1000.service");
    std::fs::create_dir_all(&named).unwrap();
    let linked = within.join("sp-4.slice/exponential-p1-s4-1.scope");
    std::fs::create_dir_all(linked.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&scope, &linked).unwrap();
    let deep = within.join("x.slice/sp-1.slice/exponential-p1-s1-1.scope");
    std::fs::create_dir_all(&deep).unwrap();
    let dotted = within.join("sp-1.slice/../sp-1.slice/exponential-p1-s1-1.scope");
    for (what, bad, under) in [("outside this compositor's slice", scope.clone(), elsewhere.clone()), ("not a scope", named, within.clone()), ("a link", linked, within.clone()), ("not directly under a space slice", deep, within.clone()), ("with ..", dotted, within.clone())] {
        let (b, u) = (bad.clone(), under);
        let taken = h.with(move |state| state.service_scope_for_test(KEY, b, u));
        assert!(taken.is_err(), "{what}: {} was taken", bad.display());
    }
    let (s, wi) = (scope.clone(), within.clone());
    h.with(move |state| state.service_scope_for_test(KEY, s, wi)).unwrap();
    std::fs::write(scope.join("cgroup.events"), "populated 0\nfrozen 0\n").unwrap();
    assert_eq!(w.stop_app(1_000).unwrap(), StopOutcome::Graceful);
}

/// #494 re-review 2 (the lead's (a)): no plain `[space]` grant on a
/// wrapper's session: not in the `wrapper-` namespace (whoever mints it,
/// computer use first or the root principal), not for a session that has
/// or had a service binding; and no binding for a session that holds a
/// plain grant already or that computer use has made.
#[test]
fn plain_grants_never_land_on_a_wrappers_session() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(2, &homes.path().join("wrapper-homes"));
    let session = |name: &str| SessionId::new(name).unwrap();
    // Computer use goes first, on the session a wrapper would use.
    let mut cu = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    let refused = failure(cu.mint(session("wrapper-0123abcd"), vec![Capability::Space], None));
    assert!(refused.code == ErrorCode::Forbidden && refused.message.starts_with(WRAPPER_SPACE) && refused.message.contains("wrapper-"), "{refused:?}");
    assert!(failure(h.ipc().mint(session("wrapper-0123abcd"), vec![Capability::Space], None)).message.contains("wrapper-"), "the root principal minted one");
    // The wrapper's own binding there still works, and is its space's.
    let (_w, _space) = service(&h, "wrapper-0123abcd", KEY, &sleeper());
    // A session that has (or had) a binding gets no plain grant.
    let token = bound(&h, "wrap-1", "wrapper:other@1/0", pin(&sleeper()));
    assert!(failure(h.ipc().mint(session("wrap-1"), vec![Capability::Space], None)).message.starts_with(WRAPPER_SPACE));
    h.ipc().revoke_grant(&token).unwrap();
    assert!(failure(h.ipc().mint(session("wrap-1"), vec![Capability::Space], None)).message.starts_with(WRAPPER_SPACE), "had one");
    // A session that computer use made, or that holds a plain grant, gets no binding.
    cu.mint(session("cu-run"), vec![Capability::Space], None).unwrap();
    grant(&h, "agent-run");
    for name in ["cu-run", "agent-run"] {
        let service = ServiceGrant { key: "wrapper:third@1/0".into(), label: "T".into(), pin: pin(&sleeper()), stop_grace_ms: 1_000 };
        let refused = failure(h.ipc().mint_service(session(name), service, None));
        assert!(refused.code == ErrorCode::Forbidden && refused.message.starts_with(WRAPPER_SPACE), "{name}: {refused:?}");
    }
}

/// #494 re-review 3: the pin binds a file: argv[0] is an absolute path (a
/// bare name would go through `PATH` at the launch, where a shadow in
/// `~/.local/bin` wins).
#[test]
fn a_pinned_program_must_be_an_absolute_path() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    for program in ["sleep", "./sleep", "bin/sleep"] {
        let service = ServiceGrant { key: KEY.into(), label: "T".into(), pin: pin(&[program.into(), "30".into()]), stop_grace_ms: 1_000 };
        let refused = failure(h.ipc().mint_service(SessionId::new("wrap-1").unwrap(), service, None));
        assert!(refused.code == ErrorCode::Invalid && refused.message.starts_with(WRAPPER_SPACE), "{program}: {refused:?}");
    }
}

/// #494 re-review 5 (the lead's (b)): the search paths a service's app
/// gets are the system's, never the person's (theirs may name folders in
/// their home any same-user process writes to); the cursor path goes.
/// The lane runs this binary with person-like values set.
#[test]
fn the_persons_search_paths_do_not_reach_a_wrappers_app() {
    let homes = tempfile::tempdir().unwrap();
    let (h, _dir) = start(1, &homes.path().join("wrapper-homes"));
    let work = tempfile::tempdir().unwrap();
    let dump = work.path().join("p.env");
    let argv = graceful(&dump);
    let (mut w, _space) = service(&h, "wrap-1", KEY, &argv);
    w.launch(argv, Default::default(), None).unwrap();
    let got = dumped(&dump);
    assert_eq!(got.get("XDG_DATA_DIRS").map(String::as_str), Some("/usr/local/share:/usr/share"));
    assert_eq!(got.get("XDG_CONFIG_DIRS").map(String::as_str), Some("/etc/xdg"));
    assert_eq!(got.get("XCURSOR_PATH"), None);
}
