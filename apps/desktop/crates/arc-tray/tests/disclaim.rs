//! #EXP-2820: the runner ARC.app starts answers to macOS for itself. This
//! binary is the app (its `main` hosts the trampoline as ARC's does); a copy
//! of it is the runner, which reports who answers for it.

use std::time::Duration;

fn main() {
    disclaim::run_trampoline_if_asked();
    if std::env::args().nth(1).as_deref() == Some("__tray") {
        let pid = std::process::id();
        println!("{{\"pid\":{pid},\"responsible\":{}}}", disclaim::responsible_pid(pid).unwrap_or(0));
        let _ = std::io::stdin().read_line(&mut String::new());
        return;
    }
    if !cfg!(target_os = "macos") {
        println!("disclaim: macOS only, nothing to test");
        return;
    }
    let dir = std::env::temp_dir().join(format!("arc-disclaim-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("exponential");
    std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
    std::env::set_var("ARC_TRAY_RUNNER", &copy);

    let (said, hear) = flume::unbounded();
    let runner = arc_tray::runner::start(arc_tray::runner::Start::Opened, move |state| {
        let _ = said.send(state);
    })
    .unwrap();
    let state = hear.recv_timeout(Duration::from_secs(30)).expect("the runner speaks").expect("a state");
    drop(runner);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(state["pid"].as_u64().is_some_and(|pid| pid != 0));
    assert_eq!(state["pid"], state["responsible"], "the runner answers for itself");
    println!("disclaim: the runner answers for itself ({state})");
}
