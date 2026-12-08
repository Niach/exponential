//! Real spaces on this machine: a program inside one looks for everything it
//! must not reach. Skipped, saying why, where the machine cannot run spaces
//! (the same answer the doctor item gives).

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("skipped: Linux only");
}

#[cfg(target_os = "linux")]
fn main() {
    member_space::run_if_requested();
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("__inside") => linux::inside(&args[2..]),
        _ => linux::all(),
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{Read as _, Write as _};
    use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
    use std::os::linux::net::SocketAddrExt as _;
    use std::os::unix::net::{SocketAddr as UnixAddr, UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::process::Child;
    use std::time::{Duration, Instant};

    use member_space::{environment, spec_line, Spec};

    /// What a test that stops its program gracefully gives it before SIGKILL.
    const GRACEFUL_SECS: u64 = 15;

    struct Dirs(PathBuf);

    impl Dirs {
        fn new(tag: &str) -> Dirs {
            let dir = std::env::temp_dir().join(format!("exp-space-test-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            for sub in ["a/data", "a/host", "b/data", "hostdata"] {
                std::fs::create_dir_all(dir.join(sub)).unwrap();
            }
            Dirs(dir.canonicalize().unwrap())
        }
        fn spec(&self, args: &[String]) -> Spec {
            Spec {
                data: self.0.join("a/data"),
                host: self.0.join("a/host"),
                tools: vec![("exponential".into(), exe())],
                args: std::iter::once("__inside".to_string()).chain(args.iter().cloned()).collect(),
                env: environment(std::env::vars()),
                instance: None,
                only: None,
                // Room for a loaded runner: a graceful stop ends in
                // milliseconds, a lost one still fails (137) well within
                // `finish`'s 30 s. Only the stubborn program waits it out.
                grace_secs: GRACEFUL_SECS,
                session: None,
            }
        }
    }

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn exe() -> PathBuf {
        std::env::current_exe().unwrap().canonicalize().unwrap()
    }

    fn launch(spec: &Spec) -> Child {
        let mut child = member_space::command(&exe()).spawn().unwrap();
        child.stdin.as_mut().unwrap().write_all(spec_line(spec).as_bytes()).unwrap();
        child
    }

    /// (exit code, stdout, stderr) within 30 s.
    fn finish(mut child: Child) -> (Option<i32>, String, String) {
        let deadline = Instant::now() + Duration::from_secs(30);
        let code = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status.code();
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let (mut out, mut err) = (String::new(), String::new());
        child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
        child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
        (code, out, err)
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|text| text.to_string()).collect()
    }

    pub fn all() {
        if let Err(reason) = member_space::probe(&exe()) {
            // #EXP-2231: the PR gate's sandbox job says the machine can.
            assert!(std::env::var("EXP_REQUIRE_SANDBOX").is_err(), "this machine must run member spaces: {reason}");
            println!("skipped: this machine runs no member spaces: {reason}");
            return;
        }
        println!("probe ... ok");
        let tests: [(&str, fn()); 14] = [
            ("the_last_save_reaches_its_remote_alone", the_last_save_reaches_its_remote_alone),
            ("no_process_names_a_writable_program", no_process_names_a_writable_program),
            ("the_control_pipe_is_not_inside", the_control_pipe_is_not_inside),
            ("a_fork_bomb_is_bounded", a_fork_bomb_is_bounded),
            ("a_hostile_tree_is_removed", a_hostile_tree_is_removed),
            ("one_run_at_a_time", one_run_at_a_time),
            ("a_group_signal_still_saves", a_group_signal_still_saves),
            ("sees_nothing_of_the_host", sees_nothing_of_the_host),
            ("the_environment_does_not_leak", the_environment_does_not_leak),
            ("only_the_instance_is_reachable", only_the_instance_is_reachable),
            ("stops_gracefully", stops_gracefully),
            ("a_program_that_will_not_stop_is_killed", a_program_that_will_not_stop_is_killed),
            ("dies_with_its_host", dies_with_its_host),
            ("a_link_is_no_directory", a_link_is_no_directory),
        ];
        let mut failed = 0;
        for (name, test) in tests {
            let ok = std::panic::catch_unwind(test).is_ok();
            failed += usize::from(!ok);
            println!("{name} ... {}", if ok { "ok" } else { "FAILED" });
        }
        assert_eq!(failed, 0, "{failed} failed");
    }

    fn sees_nothing_of_the_host() {
        let dirs = Dirs::new("sees");
        std::fs::write(dirs.0.join("b/data/secret"), "another space").unwrap();
        std::fs::write(dirs.0.join("hostdata/token"), "the host daemon").unwrap();
        std::fs::write(dirs.0.join("a/host/space.json"), "mine").unwrap();
        let name = format!("exp-space-test-{}", std::process::id());
        let _abstract = UnixListener::bind_addr(&UnixAddr::from_abstract_name(&name).unwrap()).unwrap();
        let home = std::env::var("HOME").unwrap_or_default();
        let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or("/run/user".into());
        let me = std::process::id().to_string();
        let mut list = vec!["look".to_string(), me.clone(), started_at(&me), name];
        let b = dirs.0.join("b/data/secret").to_string_lossy().into_owned();
        let host = dirs.0.join("hostdata/token").to_string_lossy().into_owned();
        // The links a member's code would plant to reach out of its directory.
        let a = dirs.0.join("a/data");
        std::os::unix::fs::symlink(&b, a.join("planted")).unwrap();
        std::os::unix::fs::symlink("/proc/1/root/home", a.join("planted2")).unwrap();
        for path in [&b, &host, &home, &runtime] {
            list.push(path.clone());
        }
        let (code, out, err) = finish(launch(&dirs.spec(&list)));
        assert_eq!((code, out.trim()), (Some(0), "ok"), "{err}");
        assert_eq!(std::fs::read_to_string(a.join("written")).unwrap(), "x", "its own directory is read-write");
        // #EXP-2558: a host process whose NUMBER the space's own processes
        // also use: the host's init is PID 1 on both sides, every time.
        list[1] = "1".into();
        list[2] = started_at("1");
        let (code, out, err) = finish(launch(&dirs.spec(&list)));
        assert_eq!((code, out.trim()), (Some(0), "ok"), "a host PID the space also numbers: {err}");
    }

    fn the_environment_does_not_leak() {
        let dirs = Dirs::new("env");
        std::env::set_var("EXP_TEST_SECRET", "leaks");
        let (code, out, err) = finish(launch(&dirs.spec(&args(&["env"]))));
        assert_eq!(code, Some(0), "{err}");
        assert!(!out.contains("leaks") && !out.contains("SSH_AUTH_SOCK") && !out.contains("DBUS"), "{out}");
        let home = std::env::var("HOME").unwrap();
        assert!(!out.contains(&home), "{out}");
    }

    fn only_the_instance_is_reachable() {
        let dirs = Dirs::new("net");
        let answering = || {
            let listener = TcpListener::bind("0.0.0.0:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut stream = stream;
                    let _ = stream.write_all(b"hello");
                }
            });
            port
        };
        let (instance, other) = (answering(), answering());
        // The machine's address on its network, when it has one.
        let lan = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|socket| socket.connect("192.0.2.1:9").and_then(|()| socket.local_addr()))
            .map_or("127.0.0.2".to_string(), |addr| addr.ip().to_string());
        let mut spec = dirs.spec(&args(&["net", &instance.to_string(), &other.to_string(), &lan]));
        spec.instance = Some(("127.0.0.1".into(), instance));
        let (code, out, err) = finish(launch(&spec));
        assert_eq!((code, out.trim()), (Some(0), "ok"), "{err}");
    }

    /// Finding 5: with `only`, nothing else is reachable, no name resolves.
    fn the_last_save_reaches_its_remote_alone() {
        let dirs = Dirs::new("only");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.write_all(b"hello");
            }
        });
        let mut spec = dirs.spec(&args(&["only", &port.to_string()]));
        spec.instance = Some(("127.0.0.1".into(), port));
        spec.only = Some(vec![("localhost".into(), 1)]);
        let (code, out, err) = finish(launch(&spec));
        assert_eq!((code, out.trim()), (Some(0), "ok"), "{err}");
    }

    fn stops_gracefully() {
        let dirs = Dirs::new("stop");
        let mut child = launch(&dirs.spec(&args(&["wait"])));
        started(&dirs);
        child.stdin.as_mut().unwrap().write_all(b"stop\n").unwrap();
        let (code, _, err) = finish(child);
        assert_eq!(code, Some(0), "{err}");
        assert!(dirs.0.join("a/data/saved").exists(), "SIGTERM reached the program");
    }

    fn a_program_that_will_not_stop_is_killed() {
        let dirs = Dirs::new("kill");
        let mut spec = dirs.spec(&args(&["stubborn"]));
        spec.grace_secs = 2;
        let mut child = launch(&spec);
        started(&dirs);
        let since = Instant::now();
        child.stdin.as_mut().unwrap().write_all(b"stop\n").unwrap();
        let (code, _, _) = finish(child);
        assert!(code.is_some() && code != Some(0));
        assert!(since.elapsed() >= Duration::from_secs(2) && since.elapsed() < Duration::from_secs(20));
    }

    fn dies_with_its_host() {
        let dirs = Dirs::new("death");
        let mut child = launch(&dirs.spec(&args(&["beat"])));
        started(&dirs);
        // SIGKILL of the launcher: nobody asks anything to stop.
        child.kill().unwrap();
        child.wait().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let beat = || std::fs::read_to_string(dirs.0.join("a/data/beat")).unwrap_or_default();
        let before = beat();
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(beat(), before, "the space's processes are gone");
    }

    /// Review finding 3: PID 1 was a fork of the launcher, its exe the host's
    /// binary through the host's writable mount.
    fn no_process_names_a_writable_program() {
        use std::os::unix::fs::PermissionsExt as _;
        let dirs = Dirs::new("exe");
        // A copy stands for the host's binary: the test must not chmod itself.
        let copy = dirs.0.join("launcher");
        std::fs::copy(exe(), &copy).unwrap();
        std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut spec = dirs.spec(&args(&["exe"]));
        spec.tools = vec![("exponential".into(), copy.clone())];
        let mut child = member_space::command(&copy).spawn().unwrap();
        child.stdin.as_mut().unwrap().write_all(spec_line(&spec).as_bytes()).unwrap();
        let (code, out, err) = finish(child);
        assert_eq!((code, out.trim()), (Some(0), "ok"), "{err}");
        assert_eq!(std::fs::metadata(&copy).unwrap().permissions().mode() & 0o7777, 0o755, "the host's binary");
    }

    /// Finding 4: the host's control pipe was PID 1's stdin.
    fn the_control_pipe_is_not_inside() {
        let dirs = Dirs::new("pipe");
        let mut child = launch(&dirs.spec(&args(&["pipe"])));
        started(&dirs);
        // Whatever the space opened, the host's end closing ends it.
        drop(child.stdin.take());
        let (code, out, err) = finish(child);
        assert!(code.is_some(), "it ended: {err}");
        assert_eq!(out.trim(), "ok", "{err}");
    }

    /// Finding 8.
    fn a_fork_bomb_is_bounded() {
        let dirs = Dirs::new("bomb");
        let (code, out, err) = finish(launch(&dirs.spec(&args(&["bomb"]))));
        assert_eq!(code, Some(0), "{err}");
        let started: u32 = out.trim().parse().unwrap();
        assert!(started > 100 && started < 5000, "{started} processes");
    }

    /// Finding 5: what a member leaves behind is deleted, links never followed.
    fn a_hostile_tree_is_removed() {
        use std::os::unix::fs::PermissionsExt as _;
        let dirs = Dirs::new("tree");
        let root = dirs.0.join("a");
        let outside = dirs.0.join("hostdata/keep");
        std::fs::write(&outside, "x").unwrap();
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("data/link")).unwrap();
        std::os::unix::fs::symlink(dirs.0.join("hostdata"), root.join("data/dirlink")).unwrap();
        let closed = root.join("data/closed/inner");
        std::fs::create_dir_all(&closed).unwrap();
        std::fs::write(closed.join("f"), "x").unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0)).unwrap();
        std::fs::set_permissions(closed.parent().unwrap(), std::fs::Permissions::from_mode(0)).unwrap();
        // Deeper than any path and any descriptor table.
        unsafe {
            let here = libc::open(c".".as_ptr(), libc::O_RDONLY);
            std::env::set_current_dir(root.join("data")).unwrap();
            for _ in 0..3000 {
                assert_eq!(libc::mkdir(c"deeeeeeeep".as_ptr(), 0o700), 0);
                assert_eq!(libc::chdir(c"deeeeeeeep".as_ptr()), 0);
            }
            libc::fchdir(here);
            libc::close(here);
        }
        member_space::remove_tree(&root).unwrap();
        assert!(!root.exists());
        assert_eq!(std::fs::metadata(&outside).unwrap().permissions().mode() & 0o777, 0o640);
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "x");
        member_space::remove_tree(&root).unwrap();
    }

    fn one_run_at_a_time() {
        let dirs = Dirs::new("lock");
        let mut first = launch(&dirs.spec(&args(&["wait"])));
        started(&dirs);
        let (code, _, err) = finish(launch(&dirs.spec(&args(&["env"]))));
        assert_eq!(code, Some(125));
        assert!(err.contains("already running"), "{err}");
        first.stdin.as_mut().unwrap().write_all(b"stop\n").unwrap();
        assert_eq!(finish(first).0, Some(0));
        assert_eq!(finish(launch(&dirs.spec(&args(&["env"])))).0, Some(0), "free again");
    }

    fn a_group_signal_still_saves() {
        let dirs = Dirs::new("group");
        let mut child = launch(&dirs.spec(&args(&["wait"])));
        started(&dirs);
        // A service stop signals the launcher too; the host then closes stdin.
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        std::thread::sleep(Duration::from_millis(200));
        assert!(child.try_wait().unwrap().is_none());
        drop(child.stdin.take());
        assert_eq!(finish(child).0, Some(0));
        assert!(dirs.0.join("a/data/saved").exists());
    }

    fn a_link_is_no_directory() {
        let dirs = Dirs::new("link");
        std::os::unix::fs::symlink("/", dirs.0.join("a/link")).unwrap();
        let mut spec = dirs.spec(&args(&["env"]));
        spec.data = dirs.0.join("a/link");
        let (code, out, err) = finish(launch(&spec));
        assert_eq!((code, out.as_str()), (Some(125), ""), "{err}");
        // And a script's package tree is no tool.
        let script = dirs.0.join("tool");
        std::fs::write(&script, "#!/bin/sh\n").unwrap();
        let mut spec = dirs.spec(&args(&["env"]));
        spec.tools.push(("claude".into(), script));
        assert_eq!(finish(launch(&spec)).0, Some(125));
    }

    fn started(dirs: &Dirs) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !dirs.0.join("a/data/started").exists() {
            assert!(Instant::now() < deadline, "the program started");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    // ── inside ────────────────────────────────────────────────────────────

    pub fn inside(args: &[String]) {
        match args[0].as_str() {
            "look" => look(&args[1..]),
            "env" => {
                for (key, value) in std::env::vars() {
                    println!("{key}={value}");
                }
                for pid in ["self", "1"] {
                    println!("{}", String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default()));
                }
            }
            "only" => {
                let port: u16 = args[1].parse().unwrap();
                assert!(hello((member_space::net::INSTANCE_ADDR, port).into()), "the instance");
                for addr in ["1.1.1.1:443", "1.1.1.1:53", "140.82.121.4:443"] {
                    let addr: SocketAddr = addr.parse().unwrap();
                    let answered = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).is_ok_and(|mut stream| {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.write_all(b"GET / HTTP/1.0\r\n\r\n");
                        stream.read(&mut [0u8; 8]).is_ok_and(|n| n > 0)
                    });
                    assert!(!answered, "{addr}");
                }
                use std::net::ToSocketAddrs as _;
                assert!(("github.com", 443).to_socket_addrs().is_err(), "a name resolved");
                println!("ok");
            }
            "exe" => exes(),
            "pipe" => pipe(),
            "bomb" => bomb(),
            "net" => net(&args[1..]),
            "wait" | "stubborn" | "beat" => run(&args[0]),
            other => panic!("{other}"),
        }
    }

    /// A process's start time (`/proc/<pid>/stat` field 22, clock ticks since
    /// boot): with its number, its identity on this machine. The space has no
    /// time namespace, so both sides read the same clock.
    fn started_at(pid: &str) -> String {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(19)).unwrap_or_default().to_string()
    }

    fn look(args: &[String]) {
        let host_pid: i32 = args[0].parse().unwrap();
        let host_start = &args[1];
        assert!(!host_start.is_empty(), "the host's start time");
        for path in &args[3..] {
            assert!(!Path::new(path).exists(), "{path} is visible");
        }
        for path in ["/var/run/docker.sock", "/run/docker.sock", "/run/dbus", "/run/user", "/home", "/root", "/tmp/.X11-unix"] {
            assert!(!Path::new(path).exists(), "{path} is visible");
        }
        for planted in ["/space/planted", "/space/planted2"] {
            assert!(std::fs::read(planted).is_err() && std::fs::read_dir(planted).is_err(), "{planted}");
        }
        // No process of the host: not listed, not signalled, not traced. A
        // process of the space may carry the host process's NUMBER (the
        // space's ids start anywhere, #EXP-2558), never its identity.
        assert!(!started_at("self").is_empty(), "a start time is readable here");
        for pid in pids() {
            assert_ne!(started_at(&pid), *host_start, "the host process is listed as {pid}");
        }
        // Where the number is free in the space, nothing answers to it (where
        // it is taken, it names that process of the space, proven above).
        if !Path::new(&format!("/proc/{host_pid}")).exists() {
            unsafe {
                assert_eq!(libc::kill(host_pid, 0), -1);
                assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
                assert_eq!(libc::ptrace(libc::PTRACE_SEIZE, host_pid, 0, 0), -1);
                let mut byte = 0u8;
                let local = libc::iovec { iov_base: (&mut byte as *mut u8).cast(), iov_len: 1 };
                let remote = libc::iovec { iov_base: 0x1000 as *mut _, iov_len: 1 };
                assert_eq!(libc::process_vm_readv(host_pid, &local, 1, &remote, 1, 0), -1);
            }
        }
        // No way back: no namespace, no mount, no privilege.
        unsafe {
            assert_eq!(libc::unshare(libc::CLONE_NEWUSER), -1);
            assert_eq!(libc::syscall(libc::SYS_clone, libc::CLONE_NEWUSER as u64 | libc::SIGCHLD as u64, 0, 0, 0, 0), -1);
            assert_eq!(libc::mount(c"none".as_ptr(), c"/tmp".as_ptr(), c"tmpfs".as_ptr(), 0, std::ptr::null()), -1);
            assert_eq!(libc::setns(0, 0), -1);
            assert_eq!(libc::syscall(libc::SYS_keyctl, 0, 0, 0, 0, 0), -1);
            assert_eq!(libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM, 0), -1);
        }
        assert!(std::fs::metadata("/usr/bin/env").is_ok());
        assert!(UnixStream::connect_addr(&UnixAddr::from_abstract_name(&args[2]).unwrap()).is_err(), "an abstract socket of the host");
        assert_eq!(std::fs::read_to_string("/exp/host/space.json").unwrap(), "mine");
        assert!(std::fs::write("/exp/host/space.json", "y").is_err());
        assert!(std::fs::write("/usr/bin/x", "y").is_err());
        std::fs::write("/space/written", "x").unwrap();
        std::fs::write("/tmp/x", "y").unwrap();
        // Ordinary programs run.
        assert!(std::process::Command::new("/bin/sh").args(["-c", "true"]).status().unwrap().success());
        println!("ok");
    }

    fn pids() -> Vec<String> {
        std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.bytes().all(|b| b.is_ascii_digit()))
            .collect()
    }

    fn exes() {
        let c = |text: String| std::ffi::CString::new(text).unwrap();
        for pid in pids() {
            for name in [format!("/proc/{pid}/exe"), "/proc/self/exe".into(), "/exp/bin/exponential".into()] {
                unsafe {
                    let path = c(name.clone());
                    assert_eq!(libc::chmod(path.as_ptr(), 0o4777), -1, "chmod {name}");
                    assert!(libc::open(path.as_ptr(), libc::O_WRONLY) < 0, "write {name}");
                    assert!(libc::open(path.as_ptr(), libc::O_RDWR) < 0, "write {name}");
                    assert_eq!(libc::truncate(path.as_ptr(), 0), -1, "truncate {name}");
                }
            }
            if pid != std::process::id().to_string() {
                assert!(std::fs::read_dir(format!("/proc/{pid}/fd")).is_err(), "/proc/{pid}/fd");
                assert!(std::fs::read(format!("/proc/{pid}/environ")).is_err(), "/proc/{pid}/environ");
                assert!(std::fs::read_dir(format!("/proc/{pid}/root/usr")).is_err(), "/proc/{pid}/root");
            }
        }
        println!("ok");
    }

    fn pipe() {
        // Hold what may be the host's pipe open for good, both ways.
        let mut held = Vec::new();
        for pid in pids() {
            for fd in 0..16 {
                let path = format!("/proc/{pid}/fd/{fd}");
                let is_null = std::fs::read_link(&path).is_ok_and(|to| to == Path::new("/dev/null"));
                if let Ok(file) = std::fs::OpenOptions::new().write(true).read(true).open(&path) {
                    if !is_null && pid != std::process::id().to_string() {
                        held.push(file);
                    }
                }
            }
        }
        println!("{}", if held.is_empty() { "ok" } else { "held" });
        std::fs::write("/space/started", "x").unwrap();
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn bomb() {
        let mut started = 0u32;
        let mut children = Vec::new();
        unsafe {
            while started < 6000 {
                let pid = libc::fork();
                if pid == 0 {
                    libc::pause();
                    libc::_exit(0);
                }
                if pid < 0 {
                    break;
                }
                children.push(pid);
                started += 1;
            }
            for pid in children {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        println!("{started}");
    }

    fn hello(addr: SocketAddr) -> bool {
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(3)) else { return false };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let mut answer = [0u8; 5];
        stream.read_exact(&mut answer).is_ok() && &answer == b"hello"
    }

    fn net(args: &[String]) {
        let (instance, other): (u16, u16) = (args[0].parse().unwrap(), args[1].parse().unwrap());
        let lan: Ipv4Addr = args[2].parse().unwrap();
        let stand_in = member_space::net::INSTANCE_ADDR;
        assert!(hello((stand_in, instance).into()), "the instance");
        for addr in [
            SocketAddr::from((stand_in, other)),
            ([127, 0, 0, 1], instance).into(),
            ([127, 0, 0, 1], other).into(),
            (lan, instance).into(),
            (lan, other).into(),
            ([198, 18, 0, 2], other).into(),
            ([0, 0, 0, 0], other).into(),
        ] {
            assert!(!hello(addr), "{addr}");
        }
        println!("ok");
    }

    fn run(what: &str) {
        static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        extern "C" fn stop(_: libc::c_int) {
            STOP.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        unsafe {
            libc::signal(libc::SIGTERM, stop as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t);
        }
        std::fs::write("/space/started", "x").unwrap();
        for beat in 0.. {
            std::thread::sleep(Duration::from_millis(50));
            std::fs::write("/space/beat", beat.to_string()).unwrap();
            if what == "wait" && STOP.load(std::sync::atomic::Ordering::SeqCst) {
                std::fs::write("/space/saved", "x").unwrap();
                return;
            }
        }
    }
}
