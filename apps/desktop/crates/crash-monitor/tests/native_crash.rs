//! #ERR-12 end to end: this binary re-runs itself as the crashing child
//! (`EXP_FORCE_CRASH`), whose monitor (this binary again) leaves a report
//! with the release and a walked stack through this crate's own code.

use std::process::Command;

fn main() {
    crash_monitor::run_monitor_if_requested();
    if let Ok(dir) = std::env::var("CRASH_TEST_DIR") {
        // #EDE-172 (P4): as eDE's helpers are once their first roundtrips are done.
        #[cfg(target_os = "linux")]
        if std::env::var_os("CRASH_TEST_NOT_DUMPABLE").is_some() && unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
            std::process::exit(4);
        }
        let setup = crash_monitor::Setup {
            dir: dir.into(),
            release: "crash-test@1.2.3".into(),
            component: "test".into(),
        };
        // #EDE-327: what an AT_SECURE process gets (no monitor, never
        // dumpable), crashing on the main thread.
        #[cfg(target_os = "linux")]
        if std::env::var_os("CRASH_TEST_INSIDE").is_some() {
            assert_eq!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) }, 0);
            crash_monitor::inside::install(&setup).unwrap();
            assert_eq!(unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) }, 0);
            inside_crash();
        }
        crash_monitor::install(setup);
        match std::env::var("CRASH_TEST_EXIT").as_deref() {
            // Exit the moment the monitor is forked: before it can read
            // its parent id, as a loaded runner once timed it (release-suite
            // run 47941489662).
            Ok("spawned") => {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                while !has_child() && std::time::Instant::now() < deadline {
                    std::hint::spin_loop();
                }
                std::process::exit(0);
            }
            Ok(_) => std::process::exit(0),
            Err(_) => {}
        }
        // The install thread crashes the process (`EXP_FORCE_CRASH`).
        std::thread::sleep(std::time::Duration::from_secs(30));
        eprintln!("never crashed");
        std::process::exit(3);
    }
    if !cfg!(any(target_os = "linux", target_os = "macos", target_os = "windows")) {
        return;
    }
    // #EDE-172 (P4): a process that refuses ptrace (PR_SET_DUMPABLE 0)
    // still leaves its walked report (Linux).
    let not_dumpable: &[(&str, &[&str])] = if cfg!(target_os = "linux") { &[("not-dumpable", &["SIGSEGV"])] } else { &[] };
    let cases: Vec<(&str, &[&str])> = [("segv", &["SIGSEGV", "EXC_BAD_ACCESS", "EXCEPTION_ACCESS_VIOLATION_WRITE"][..]), ("abort", &["SIGABRT", "EXC_CRASH", "EXCEPTION_STACK_BUFFER_OVERRUN"][..])].into_iter().chain(not_dumpable.iter().copied()).collect();
    for (kind, expected) in cases {
        let dir = tempdir(kind);
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.env("CRASH_TEST_DIR", &dir).env("EXP_FORCE_CRASH", if kind == "not-dumpable" { "segv" } else { kind });
        if kind == "not-dumpable" {
            child.env("CRASH_TEST_NOT_DUMPABLE", "1");
        }
        let status = child.status().unwrap();
        assert!(!status.success(), "{kind}: the child must die");
        // The monitor finishes the report before acking the crash, so it
        // is there once the child is gone.
        let pending = crash_monitor::pending(&dir);
        assert_eq!(pending.len(), 1, "{kind}: one report in {}", dir.display());
        let crash = &pending[0].1;
        assert_eq!(crash.release, "crash-test@1.2.3");
        assert!(expected.contains(&crash.kind.as_str()), "{kind}: kind {}", crash.kind);
        let main = crash.modules.iter().position(|m| m.main).expect("the main module is in the stack");
        assert!(crash.modules[main].debug_id.is_some(), "{kind}: the main module has a debug id");
        let ours = crash.frames.iter().filter(|f| f.module == Some(main)).count();
        assert!(ours >= 3, "{kind}: at least 3 frames in this binary, got {}: {:#?}", ours, crash.frames);
        let event = crash.to_event();
        assert_eq!(event.release.as_deref(), Some("crash-test@1.2.3"));
        assert!(!dir.read_dir().unwrap().any(|e| e.unwrap().path().extension().is_some_and(|x| x == "dmp")), "{kind}: the dump is deleted");
        println!("{kind}: {} ({} frames, {} in this binary)", crash.reason, crash.frames.len(), ours);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[cfg(target_os = "linux")]
    inside_report();
    no_monitor_outlives_its_parent();
    println!("native_crash: ok");
}

fn tempdir(kind: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("exp-crash-test-{}-{kind}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Any of this process's threads has a child (Linux `children`).
fn has_child() -> bool {
    std::fs::read_dir("/proc/self/task").is_ok_and(|tasks| {
        tasks.flatten().any(|t| std::fs::read_to_string(t.path().join("children")).is_ok_and(|c| !c.trim().is_empty()))
    })
}

/// A parent that exits right after `install` (before or after the monitor
/// connected, or right as it is forked) leaves no monitor behind.
fn no_monitor_outlives_its_parent() {
    if !cfg!(unix) {
        return;
    }
    no_monitor_outlives("exit", "1");
    if cfg!(target_os = "linux") {
        no_monitor_outlives("exit-spawned", "spawned");
    }
}

fn no_monitor_outlives(kind: &str, exit: &str) {
    let dir = tempdir(kind);
    let status = Command::new(std::env::current_exe().unwrap()).env("CRASH_TEST_DIR", &dir).env("CRASH_TEST_EXIT", exit).status().unwrap();
    assert!(status.success());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let tag = dir.to_string_lossy().into_owned();
    loop {
        let alive = std::fs::read_dir("/proc")
            .map(|procs| {
                procs.flatten().any(|p| std::fs::read(p.path().join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(&tag)))
            })
            .unwrap_or(false);
        if !alive {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{kind}: a monitor outlived its parent");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    println!("{kind}: no monitor left");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
#[inline(never)]
fn inside_crash() {
    // SAFETY: none; a write through a null pointer.
    unsafe { std::ptr::null_mut::<u32>().write_volatile(0xdead) };
}

/// #EDE-327: the in-process report of a process that stays non-dumpable.
#[cfg(target_os = "linux")]
fn inside_report() {
    let dir = tempdir("inside");
    let status = Command::new(std::env::current_exe().unwrap()).env("CRASH_TEST_DIR", &dir).env("CRASH_TEST_INSIDE", "1").status().unwrap();
    use std::os::unix::process::ExitStatusExt as _;
    assert_eq!(status.signal(), Some(libc::SIGSEGV), "inside: killed by the signal itself, {status:?}");
    assert!(!status.core_dumped(), "inside: no core");
    let pending = crash_monitor::pending(&dir);
    assert_eq!(pending.len(), 1, "inside: one report");
    let crash = &pending[0].1;
    assert_eq!((crash.kind.as_str(), crash.release.as_str()), ("SIGSEGV", "crash-test@1.2.3"));
    assert_eq!(crash.address, 0);
    let main = crash.modules.iter().position(|m| m.main).expect("inside: the main module is in the stack");
    assert!(crash.modules[main].debug_id.is_some(), "inside: the main module has a debug id");
    assert_eq!(crash.frames[0].module, Some(main), "inside: the crashing pc is in this binary");
    let ours = crash.frames.iter().filter(|f| f.module == Some(main)).count();
    let _ = crash.to_event();
    println!("inside: {} ({} frames, {} in this binary)", crash.reason, crash.frames.len(), ours);
    let _ = std::fs::remove_dir_all(&dir);
}
