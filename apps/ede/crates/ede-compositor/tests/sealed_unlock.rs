//! #EDE-79, end to end: the person types the password into the real
//! `exponential-sealed lock` and the session unlocks. The headless
//! compositor runs the real client in a runtime directory of its own; the
//! only fake is PAM (a stub `libpam.so.0` the client finds through
//! `LD_LIBRARY_PATH`, which accepts one test password). Needs the built
//! binary: `EDE_SEALED_BIN=<path> cargo test -p ede-compositor --test sealed_unlock -- --ignored`.
//! #ERR-29: and it locks and unlocks whatever its error reporting does.
//! #EDE-209: and what the person typed survives a mode change of the output.

mod common;

use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

use common::Session;
use ede_compositor::{backend::headless::Harness, lock::LockState, Config};
use smithay::reexports::wayland_server::{backend::ObjectId, Resource};
use ede_protocol::{Error, ErrorCode};
use smithay::backend::input::KeyState;

const RED: u32 = 0xffff_0000;
// xkb codes (evdev + 8) on the us layout.
const A: u32 = 30 + 8;
const S: u32 = 31 + 8;
const D: u32 = 32 + 8;
const F: u32 = 33 + 8;
const ENTER: u32 = 28 + 8;

/// PAM that accepts the password `asdf`; `fdsa` is right too, but its
/// account has expired (#EDE-69).
const PAM_STUB: &str = r#"
#include <stdlib.h>
#include <string.h>
struct pam_message { int msg_style; const char *msg; };
struct pam_response { char *resp; int resp_retcode; };
struct pam_conv { int (*conv)(int, const struct pam_message **, struct pam_response **, void *); void *appdata_ptr; };
static struct pam_conv saved;
static int expired;
int pam_start(const char *service, const char *user, const struct pam_conv *conv, void **handle) { saved = *conv; *handle = &saved; return 0; }
int pam_authenticate(void *handle, int flags) {
    struct pam_message ask = { 1, "Password: " };
    const struct pam_message *asks = &ask;
    struct pam_response *answer = 0;
    if (saved.conv(1, &asks, &answer, saved.appdata_ptr) != 0 || !answer || !answer->resp) return 7;
    int ok = strcmp(answer->resp, "asdf") == 0;
    expired = strcmp(answer->resp, "fdsa") == 0;
    free(answer->resp);
    free(answer);
    return ok || expired ? 0 : 7;
}
int pam_acct_mgmt(void *handle, int flags) { return expired ? 13 : 0; }
int pam_end(void *handle, int status) { return 0; }
const char *pam_strerror(void *handle, int error) { return error == 13 ? "User account has expired" : "Authentication failure"; }
"#;

/// Each test points the process's `XDG_RUNTIME_DIR`
/// (which the compositor and the lock client it starts read) at a
/// directory of its own: one at a time.
static ENV: Mutex<()> = Mutex::new(());

/// Builds the PAM stub into `dir` and points the process's runtime
/// directory at one of its own there (the lock client gets it). The stub
/// reaches the lock client by its argv alone ([`stubbed`]): #EDE-322, the
/// compositor hands a sealed prompt no `LD_LIBRARY_PATH` of its own. Call
/// it holding [`ENV`].
fn stub_pam(dir: &Path) {
    let (source, runtime) = (dir.join("pam.c"), dir.join("run"));
    std::fs::write(&source, PAM_STUB).unwrap();
    std::fs::create_dir(&runtime).unwrap();
    let built = std::process::Command::new("cc").args(["-shared", "-fPIC", "-o"]).arg(dir.join("libpam.so.0")).arg(&source).status().unwrap();
    assert!(built.success(), "the PAM stub did not build");
    // Under ENV: no other test reads the environment meanwhile.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &runtime);
    }
}

/// `exponential-sealed lock` with the PAM stub in `dir` in front of the
/// system's libpam (and `env`'s other variables), never the real one.
fn stubbed(dir: &Path, env: Vec<String>, bin: &str) -> Vec<String> {
    ["/usr/bin/env".to_string(), format!("LD_LIBRARY_PATH={}", dir.display())].into_iter().chain(env).chain([bin.to_string(), "lock".into()]).collect()
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The person types `keys`.
fn type_keys(h: &Harness, keys: &[u32]) {
    for &code in keys {
        for state in [KeyState::Pressed, KeyState::Released] {
            h.with(move |ede| ede.keyboard_key(code.into(), state, 0));
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

fn is_locked(h: &Harness) -> bool {
    h.with(|ede| ede.is_locked())
}

/// Does the output show the danger tone (the lock's error line)?
/// The destructive red (#ff6467): bright red with some blue. #EDE-235: the
/// Rerusted focus ring (#ba4f1f, darker, almost no blue) is not an error.
fn shows_an_error(h: &Harness) -> bool {
    h.capture(0).pixels.iter().any(|p| {
        let (r, g, b) = ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
        r > 0xe0 && g < 0x90 && (0x40..0x90).contains(&b)
    })
}

#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn the_password_typed_into_the_real_lock_client_unlocks() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let bin = std::env::var("EDE_SEALED_BIN").expect("EDE_SEALED_BIN");
    let dir = tempfile::tempdir().unwrap();
    // The lock client inherits both: its own runtime directory, and the
    // stub in front of the system's libpam.
    stub_pam(dir.path());
    let mut config = Config::default();
    config.keyboard.layout = "us".into();
    let h = Harness::start(config, &[(800, 600)]);
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let t = app.toplevel("app");
    app.draw(&t, 300, 200, RED);
    wait("the window never got the keyboard", || {
        app.roundtrip();
        app.state.keyboard_focus.is_some()
    });

    h.with(|ede| ede.listen().map(|_| ())).unwrap();
    let first = stubbed(dir.path(), vec![], &bin);
    h.with(move |ede| ede.begin_sealed_lock_with(first));
    wait("the lock client never took the keyboard", || {
        h.with(|ede| ede.desk.seat.get_keyboard().unwrap().current_focus().is_some_and(|f| ede.is_lock_surface(&f)))
    });
    wait("the prompt never showed", || h.capture(0).pixels.iter().any(|p| p & 0x00ff_ffff != 0));
    assert!(!shows_an_error(&h));
    let token = h.with(|ede| match &ede.lock {
        LockState::Sealed(s) => s.token.clone(),
        _ => panic!("not sealed-locked"),
    });

    // A wrong password: still locked, and the prompt says so.
    type_keys(&h, &[S, D, F, A, ENTER]);
    wait("a wrong password showed no error", || shows_an_error(&h));
    assert!(is_locked(&h), "a wrong password unlocked");

    // The grant in another process's hands opens nothing.
    match h.ipc_with(token.clone()).unwrap().unlock() {
        Err(Error::Failed(f)) => assert_eq!(f.code, ErrorCode::Forbidden),
        other => panic!("a stolen grant: {other:?}"),
    }
    assert!(is_locked(&h), "a stolen grant unlocked the session");

    // The right one: unlocked, the grant gone, the window types again.
    // Typed straight away: the wrong one is gone from the field (#EDE-81).
    type_keys(&h, &[A, S, D, F, ENTER]);
    wait("the right password did not unlock", || !is_locked(&h));
    assert!(h.ipc_with(token).is_err(), "the unlock grant outlived the lock");
    wait("the window did not get the keyboard back", || {
        app.roundtrip();
        app.state.keyboard_focus.as_ref() == Some(&t.surface)
    });
    type_keys(&h, &[A]);
    wait("the window did not get the next key", || {
        app.roundtrip();
        app.state.keys == [A - 8]
    });

    // #ERR-29: the lock client reports through ede-observability now. A
    // lock that cannot start because of its error reporting is worse than
    // no report: it locks and unlocks with reporting off; on, with a
    // server that takes the connection and never answers (a crash report
    // of an earlier launch waiting to go); and on, with the crash monitor
    // unable to start. A start that waited on any of it would take the
    // config fetch's 10 s at least.
    let tarpit = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    tarpit.set_nonblocking(true).unwrap();
    let server = format!("http://{}", tarpit.local_addr().unwrap());
    // The calls it took, held open and never answered until the test ends.
    let mut calls = Vec::new();
    let reporting = dir.path().join("reporting");
    let (data, cache, config) = (reporting.join("data"), reporting.join("cache"), reporting.join("config"));
    let crashes = cache.join("exponential-desktop").join("crashes");
    for d in [&data, &crashes, &config] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(data.join("accounts.json"), format!(r#"{{"accounts":[{{"instanceUrl":"{server}","userId":"u-test"}}]}}"#)).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    std::fs::write(
        crashes.join("6c8f0b2c-9c55-4c8a-9b0f-0f3c1f0e9a11.json"),
        format!(r#"{{"id":"6c8f0b2c-9c55-4c8a-9b0f-0f3c1f0e9a11","release":"exponential-ede@0.2.28","component":"compositor","timestamp":{now},"os":"Linux","os_version":null,"arch":"x86_64","kind":"SIGSEGV","reason":"SIGSEGV / SEGV_MAPERR","address":0,"thread_id":7,"thread_name":null,"frames":[{{"address":4096,"module":0,"trust":"context"}}],"modules":[{{"code_file":"/usr/bin/exponential-compositor","base":0,"size":65536,"debug_id":"b0b1b2b3-b4b5-b6b7-b8b9-babbbcbdbebf","code_id":null,"debug_file":null,"main":true}}]}}"#),
    )
    .unwrap();
    let not_a_directory = reporting.join("not-a-directory");
    std::fs::write(&not_a_directory, "").unwrap();
    let on = |cache: &std::path::Path| {
        vec![
            "EXP_DIAGNOSTICS=1".to_string(),
            format!("EXP_DATA_DIR={}", data.display()),
            format!("XDG_CACHE_HOME={}", cache.display()),
            format!("XDG_CONFIG_HOME={}", config.display()),
            "EXP_SENTRY_DSN=https://publickey@glitchtip.example/9".to_string(),
        ]
    };
    // The case, its environment, and whether it has a report to send (the
    // earlier launch's crash report).
    let cases = [
        ("reporting off", vec!["EXP_DIAGNOSTICS=0".to_string()], false),
        ("a server that never answers", on(&cache), true),
        ("no crash monitor (its directory cannot be made)", on(&not_a_directory), false),
    ];
    for (case, env, reports) in cases {
        let argv = stubbed(dir.path(), env, &bin);
        let started = Instant::now();
        h.with(move |ede| ede.begin_sealed_lock_with(argv));
        wait(&format!("{case}: the lock client never took the keyboard"), || {
            h.with(|ede| ede.desk.seat.get_keyboard().unwrap().current_focus().is_some_and(|f| ede.is_lock_surface(&f)))
        });
        let took = started.elapsed();
        assert!(took < Duration::from_secs(10), "{case}: the lock waited on its error reporting ({took:?})");
        assert!(is_locked(&h), "{case}");
        if reports {
            // The report did try to go: the never-answering server was
            // called. #EDE-188: it goes out in the background, so the call
            // is waited for while this lock is up (a single look after the
            // cases missed it on a busy runner); the unlock below then runs
            // with the report hanging on the server.
            wait(&format!("{case}: reporting was on, the server was never called"), || match tarpit.accept() {
                Ok((call, _)) => {
                    calls.push(call);
                    true
                }
                Err(_) => false,
            });
        }
        type_keys(&h, &[A, S, D, F, ENTER]);
        wait(&format!("{case}: the right password did not unlock"), || !is_locked(&h));
        eprintln!("{case}: locked in {took:?}, unlocked");
    }
}

/// #EDE-69: a right password PAM refuses for another reason (an expired
/// account) stays locked with an error, and `asdf` still unlocks after it.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn a_refusal_that_is_no_wrong_password_says_so() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let bin = std::env::var("EDE_SEALED_BIN").expect("EDE_SEALED_BIN");
    let dir = tempfile::tempdir().unwrap();
    stub_pam(dir.path());
    let mut config = Config::default();
    config.keyboard.layout = "us".into();
    let h = Harness::start(config, &[(1280, 720)]);
    h.with(|ede| ede.listen().map(|_| ())).unwrap();
    let argv = stubbed(dir.path(), vec![], &bin);
    h.with(move |ede| ede.begin_sealed_lock_with(argv));
    wait("the lock client never took the keyboard", || {
        h.with(|ede| ede.desk.seat.get_keyboard().unwrap().current_focus().is_some_and(|f| ede.is_lock_surface(&f)))
    });
    wait("the prompt never covered the output", || covers(&h, (1280, 720)));
    type_keys(&h, &[F, D, S, A, ENTER]);
    wait("the refusal showed no error", || shows_an_error(&h));
    assert!(is_locked(&h), "an expired account unlocked");
    type_keys(&h, &[A, S, D, F, ENTER]);
    wait("the right password did not unlock", || !is_locked(&h));
}

/// The lock client's surfaces, by id.
fn lock_surfaces(h: &Harness) -> Vec<ObjectId> {
    h.with(|ede| ede.sealed_lock_surfaces().into_iter().map(|(_, s)| s.id()).collect())
}

/// The surface with the keyboard.
fn keyboard_on(h: &Harness) -> Option<ObjectId> {
    h.with(|ede| ede.desk.seat.get_keyboard().unwrap().current_focus().map(|f| f.id()))
}

/// Output 0 shows the lock's background up to its far corner, at `size`:
/// the lock surface covers the output at its new mode.
fn covers(h: &Harness, (w, h_): (i32, i32)) -> bool {
    let frame = h.capture(0);
    let background = frame.at(4, 4);
    (frame.width, frame.height) == (w, h_) && background & 0x00ff_ffff != 0 && frame.at(w - 4, h_ - 4) == background
}

/// #EDE-209: a mode change while locked (the Displays page or
/// `exponential-ctl set_output`, and one under the session: a VM window
/// resized, a monitor's new EDID) keeps the lock surface: it follows the
/// new size, what the person typed stays in the field and the keyboard on
/// it. Half the password before each change, the rest after: it unlocks.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn what_was_typed_survives_a_mode_change() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let bin = std::env::var("EDE_SEALED_BIN").expect("EDE_SEALED_BIN");
    let dir = tempfile::tempdir().unwrap();
    stub_pam(dir.path());
    let mut config = Config::default();
    config.keyboard.layout = "us".into();
    let h = Harness::start(config, &[(800, 600)]);
    h.with(|ede| ede.listen().map(|_| ())).unwrap();
    let argv = stubbed(dir.path(), vec![], &bin);
    h.with(move |ede| ede.begin_sealed_lock_with(argv));
    wait("the lock client never took the keyboard", || {
        h.with(|ede| ede.desk.seat.get_keyboard().unwrap().current_focus().is_some_and(|f| ede.is_lock_surface(&f)))
    });
    wait("the prompt never covered the output", || covers(&h, (800, 600)));
    let surface = lock_surfaces(&h);
    assert_eq!(surface.len(), 1);

    // Through the Displays page (`set_output`).
    type_keys(&h, &[A, S]);
    h.ipc().set_output("HEADLESS-1", Some("1024x768"), None, None).unwrap();
    wait("the lock surface did not follow the new mode", || covers(&h, (1024, 768)));
    assert_eq!(lock_surfaces(&h), surface, "the mode change reopened the lock surface");
    assert_eq!(keyboard_on(&h).as_ref(), surface.first(), "the mode change took the keyboard off the lock");

    // Under the session (the backend changed the mode itself).
    type_keys(&h, &[D]);
    h.with(|ede| {
        let output = ede.output_named("HEADLESS-1").unwrap();
        output.change_current_state(Some(smithay::output::Mode { size: (1600, 900).into(), refresh: 60_000 }), None, None, None);
        ede.output_resized(&output);
    });
    wait("the lock surface did not follow the backend's mode", || covers(&h, (1600, 900)));
    assert_eq!(lock_surfaces(&h), surface, "the backend's mode change reopened the lock surface");
    assert_eq!(keyboard_on(&h).as_ref(), surface.first(), "the backend's mode change took the keyboard off the lock");
    assert!(!shows_an_error(&h));

    // The rest of the password: what was typed before both changes is still in the field.
    type_keys(&h, &[F, ENTER]);
    let deadline = Instant::now() + Duration::from_secs(30);
    while is_locked(&h) {
        assert!(!shows_an_error(&h), "the text typed before the mode changes was lost: the rest of the password alone was refused");
        assert!(Instant::now() < deadline, "the password typed across the mode changes did not unlock");
        std::thread::sleep(Duration::from_millis(50));
    }
}
