//! ERR-48: a process out of file descriptors gets an error from the shared
//! HTTP client, never a panic; rebuilds hold no descriptors past their
//! client; and the open-file limit is raised at start. One test in its own
//! binary: it lowers RLIMIT_NOFILE for the whole process.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::fs::File;

fn soft_limit(soft: u64) {
    let (_, hard) = api::fd_limit::current().unwrap();
    let limit = libc::rlimit { rlim_cur: soft as libc::rlim_t, rlim_max: hard as libc::rlim_t };
    // SAFETY: a plain syscall on a struct we own.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) }, 0);
}

/// Open descriptors right now, by kind (Linux: /proc/self/fd's link targets,
/// `socket`, `pipe`, `anon_inode`, a path…).
#[cfg(target_os = "linux")]
fn open_fds() -> BTreeMap<String, usize> {
    let mut kinds = BTreeMap::new();
    for entry in std::fs::read_dir("/proc/self/fd").unwrap().flatten() {
        let Ok(target) = std::fs::read_link(entry.path()) else { continue };
        let target = target.to_string_lossy().into_owned();
        let kind = target.split(['[', ':']).next().unwrap_or_default().to_string();
        *kinds.entry(kind).or_default() += 1;
    }
    kinds
}

/// macOS: /dev/fd lists this process's descriptors.
#[cfg(not(target_os = "linux"))]
fn open_fds() -> BTreeMap<String, usize> {
    BTreeMap::from([("all".to_string(), std::fs::read_dir("/dev/fd").unwrap().count())])
}

fn total(kinds: &BTreeMap<String, usize>) -> usize {
    kinds.values().sum()
}

/// Hold every descriptor the limit still allows.
fn exhaust() -> Vec<File> {
    let mut held = Vec::new();
    loop {
        match File::open("/dev/null") {
            Ok(file) => held.push(file),
            Err(err) => {
                assert_eq!(err.raw_os_error(), Some(libc::EMFILE), "{err}");
                return held;
            }
        }
    }
}

#[test]
fn out_of_descriptors_fails_softly_and_the_limit_is_raised() {
    // The raise: from macOS's default 256 up to the hard limit, capped.
    soft_limit(256);
    let (_, hard) = api::fd_limit::current().unwrap();
    let raised = api::fd_limit::raise().unwrap();
    assert_eq!(raised.from, 256);
    assert_eq!(raised.to, api::fd_limit::target(256, hard));
    assert_eq!(api::fd_limit::current().unwrap().0, raised.to);

    // Out of descriptors, the first build fails: an error, not a panic.
    let held = exhaust();
    api::http::init();
    let err = api::http::shared().expect_err("a client built with no descriptors left");
    eprintln!("out of descriptors: {err}");
    // To tRPC and auth it is a transient transport error.
    assert!(matches!(api::ApiError::from(err), api::ApiError::Transport { offline: false, .. }));

    // Descriptors back: the next call builds it.
    drop(held);
    api::http::shared().expect("a client once descriptors are free");

    // A rebuild while out of descriptors keeps the old client.
    let held = exhaust();
    api::http::reset_blocking("test: exhausted");
    let kept = api::http::shared();
    drop(held);
    assert!(kept.is_ok(), "the old client stays after a failed rebuild");
    drop(kept);

    // Rebuilds release what the client they replace held.
    api::http::reset_blocking("test: warm");
    let before = open_fds();
    for round in 0..20 {
        api::http::reset_blocking(&format!("test round {round}"));
    }
    let after = open_fds();
    eprintln!("descriptors by kind: before {before:?}, after 20 rebuilds {after:?}");
    assert!(total(&after) <= total(&before) + 2, "rebuilds leaked descriptors: before {before:?}, after {after:?}");
}
