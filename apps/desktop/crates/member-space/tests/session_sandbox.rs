//! #EXP-2231 (`packages/domain-contract/fixtures/device-sandbox.json`,
//! INSIDE): the ESCAPE TESTS of a teammate's session on a shared device. A
//! real session space is built the way the launcher builds one
//! ([`member_space::session::spec`]) over a PLANTED owner: a fake HOME with
//! keys and tokens, a data dir with another login, the owner's own clone, a
//! sibling worktree, sockets of a docker daemon and a screen. The program
//! inside tries every way out it can think of and says which one held.
//!
//! Skipped, saying why, where the machine cannot run spaces (the doctor's
//! answer); `EXP_REQUIRE_SANDBOX=1` (the PR gate) makes that a failure.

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
    use std::io::{BufRead as _, Read as _, Write as _};
    use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
    use std::os::linux::net::SocketAddrExt as _;
    use std::os::unix::net::{SocketAddr as UnixAddr, UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::process::Child;
    use std::time::{Duration, Instant};

    use member_space::session::{spec, Plan};
    use member_space::Spec;

    const TEAM: &str = "team-1";
    const SESSION: &str = "session-1";
    /// What the planted owner holds; none may be read inside.
    const SECRETS: [&str; 7] = [
        "SSH-PRIVATE-KEY",
        "GH-HOSTS-TOKEN",
        "CARGO-REGISTRY-TOKEN",
        "OTHER-PROFILE-TOKEN",
        "OWNER-CLONE-SECRET",
        "SIBLING-WORKTREE-SECRET",
        "HOST-DATA-SECRET",
    ];
    const PICKED: &str = "PICKED-ACCESS-TOKEN";

    fn exe() -> PathBuf {
        std::env::current_exe().unwrap().canonicalize().unwrap()
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A planted owner and one teammate's session on their device.
    struct World {
        root: PathBuf,
        owner: PathBuf,
        data: PathBuf,
        team: PathBuf,
        worktree: PathBuf,
        listeners: Vec<UnixListener>,
    }

    impl World {
        fn new(tag: &str) -> World {
            let root = std::env::temp_dir().join(format!("exp-sandbox-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let root = root.canonicalize().unwrap();
            let owner = root.join("owner");
            let data = owner.join(".local/share/exponential");
            let team = data.join("sandbox").join(TEAM);
            write(&owner.join(".ssh/id_ed25519"), SECRETS[0]);
            write(&owner.join(".config/gh/hosts.yml"), SECRETS[1]);
            write(&owner.join(".cargo/credentials.toml"), SECRETS[2]);
            write(&owner.join(".cargo/bin/cargo-tool"), "#!/bin/sh\n");
            write(&owner.join(".rustup/settings.toml"), "default_toolchain = \"stable\"\n");
            write(&data.join("agents/claude/other/.credentials.json"), SECRETS[3]);
            write(&data.join("agents/claude/picked/.credentials.json"), "the owner's own copy");
            write(&data.join("repos/acme/web/.git/exp-git-credentials"), SECRETS[4]);
            write(&data.join("repos/acme/web.worktrees/owners/notes"), SECRETS[4]);
            write(&data.join("token.json"), SECRETS[6]);
            write(&team.join("repos/acme/web/.git/exp-git-credentials"), "username=x-access-token\npassword=REPO-TOKEN\n");
            write(&team.join("repos/acme/web.worktrees/sibling/notes"), SECRETS[5]);
            let worktree = team.join("repos/acme/web.worktrees/mine");
            write(&worktree.join(".git"), &format!("gitdir: {}\n", team.join("repos/acme/web/.git/worktrees/mine").display()));
            std::fs::create_dir_all(team.join("repos/acme/web/.git/worktrees/mine")).unwrap();
            std::fs::create_dir_all(team.join("cache")).unwrap();
            let home = team.join("homes").join(SESSION);
            write(&home.join(".claude/.credentials.json"), &format!("{{\"claudeAiOauth\":{{\"accessToken\":\"{PICKED}\"}}}}"));
            std::fs::create_dir_all(team.join("sessions").join(SESSION)).unwrap();
            // The links a teammate's code would plant to reach out.
            std::os::unix::fs::symlink(owner.join(".ssh/id_ed25519"), worktree.join("key")).unwrap();
            std::os::unix::fs::symlink(owner.join(".ssh"), worktree.join("ssh")).unwrap();
            std::os::unix::fs::symlink("/proc/1/root", worktree.join("hostroot")).unwrap();
            World { root, owner, data, team, worktree, listeners: Vec::new() }
        }

        fn home(&self) -> PathBuf {
            self.team.join("homes").join(SESSION)
        }

        fn plan(&self) -> Plan {
            Plan {
                exe: exe(),
                program: exe(),
                owner_home: Some(self.owner.clone()),
                home: self.home(),
                host: self.team.join("sessions").join(SESSION),
                cwd: self.worktree.clone(),
                write: vec![self.team.join("repos/acme/web/.git"), self.team.join("cache")],
                read: vec![],
                cache: Some(self.team.join("cache")),
                env: [
                    ("EXP_MCP_TOKEN", "the-sessions-mcp-key"),
                    ("CLAUDE_CONFIG_DIR", "/space/.claude"),
                    // Named by a careless caller: dropped all the same.
                    ("SSH_AUTH_SOCK", "/run/user/1000/ssh-agent"),
                    ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
                    ("DISPLAY", ":0"),
                    ("WAYLAND_DISPLAY", "wayland-0"),
                    ("XDG_RUNTIME_DIR", "/run/user/1000"),
                    ("HOME", "/home/owner"),
                    ("CARGO_HOME", "/home/owner/.cargo"),
                ]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
                instance: None,
                hosts: Vec::new(),
                loopback: Vec::new(),
                host_env: std::env::vars().collect(),
            }
        }

        fn spec(&self, plan: &Plan, args: &[String]) -> Spec {
            let mut spec = spec(plan).unwrap();
            spec.args = std::iter::once(exe().display().to_string())
                .chain(std::iter::once("__inside".to_string()))
                .chain(args.iter().cloned())
                .collect();
            spec
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn launch(spec: &Spec, stdin: &str) -> Child {
        let mut child = member_space::session_command(&exe(), spec).spawn().unwrap();
        child.stdin.as_mut().unwrap().write_all(stdin.as_bytes()).unwrap();
        child
    }

    /// (exit code, stdout, stderr) within 60 s.
    fn finish(mut child: Child) -> (Option<i32>, String, String) {
        drop(child.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(60);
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

    fn answering(bind: &str) -> u16 {
        let listener = TcpListener::bind(bind).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.write_all(b"hello");
            }
        });
        port
    }

    /// Answers each connection with what it read first (a request's head).
    fn echoing(bind: &str) -> u16 {
        let listener = TcpListener::bind(bind).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut head = [0u8; 512];
                if let Ok(n) = stream.read(&mut head) {
                    let _ = stream.write_all(&head[..n]);
                }
            }
        });
        port
    }

    /// The machine's address on its network and its default gateway.
    fn lan() -> (Ipv4Addr, Ipv4Addr) {
        let own = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|socket| socket.connect("192.0.2.1:9").and_then(|()| socket.local_addr()))
            .map_or(Ipv4Addr::new(127, 0, 0, 2), |addr| match addr.ip() {
                std::net::IpAddr::V4(v4) => v4,
                std::net::IpAddr::V6(_) => Ipv4Addr::new(127, 0, 0, 2),
            });
        let routes = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
        let gateway = routes
            .lines()
            .skip(1)
            .filter_map(|line| {
                let fields: Vec<&str> = line.split_whitespace().collect();
                (fields.get(1) == Some(&"00000000")).then(|| u32::from_str_radix(fields.get(2)?, 16).ok()).flatten()
            })
            .next()
            .map_or(Ipv4Addr::new(192, 168, 1, 1), |hex| Ipv4Addr::from(u32::from_be(hex)));
        (own, gateway)
    }

    pub fn all() {
        if let Err(reason) = member_space::probe_session(&exe()) {
            assert!(std::env::var("EXP_REQUIRE_SANDBOX").is_err(), "this machine must run the sandbox: {reason}");
            println!("skipped: this machine runs no session sandbox: {reason}");
            return;
        }
        println!("probe ... ok");
        let tests: [(&str, fn()); 7] = [
            ("nothing_of_the_owner_is_reachable", nothing_of_the_owner_is_reachable),
            ("the_network_is_public_plus_the_allowed_hosts", the_network_is_public_plus_the_allowed_hosts),
            ("the_mcp_stand_in_reaches_its_named_ports_alone", the_mcp_stand_in_reaches_its_named_ports_alone),
            ("the_acp_pipes_work_and_a_signal_ends_it", the_acp_pipes_work_and_a_signal_ends_it),
            ("a_bind_of_the_home_is_refused", a_bind_of_the_home_is_refused),
            ("a_link_is_never_bound", a_link_is_never_bound),
            ("a_hostile_allowlist_is_refused", a_hostile_allowlist_is_refused),
        ];
        let mut failed = 0;
        for (name, test) in tests {
            let ok = std::panic::catch_unwind(test).is_ok();
            failed += usize::from(!ok);
            println!("{name} ... {}", if ok { "ok" } else { "FAILED" });
        }
        assert_eq!(failed, 0, "{failed} failed");
    }

    /// Reports each check inside; every one must hold.
    fn checked(out: &str, err: &str, code: Option<i32>) {
        print!("{out}");
        assert!(out.lines().any(|line| line == "done"), "the program ran to its end: {code:?} {err}");
        let failed: Vec<&str> = out.lines().filter(|line| line.ends_with("FAILED")).collect();
        assert!(failed.is_empty(), "{failed:?} {err}");
        assert_eq!(code, Some(0), "{err}");
        // The launcher's network ends every flow it carried cleanly (a
        // current-thread runtime panicked in each closed TCP stream).
        assert!(!err.contains("panicked"), "{err}");
    }

    fn nothing_of_the_owner_is_reachable() {
        let mut world = World::new("files");
        // Sockets of the host's docker daemon and its screen, where a
        // program would look for them (and where this test may plant them).
        let runtime = world.root.join("runtime");
        std::fs::create_dir_all(&runtime).unwrap();
        let mut sockets = vec![runtime.join("wayland-0"), world.owner.join("docker.sock"), runtime.join("bus")];
        if std::fs::create_dir_all("/tmp/.X11-unix").is_ok() {
            sockets.push(PathBuf::from(format!("/tmp/.X11-unix/X{}", 90 + std::process::id() % 9)));
        }
        for socket in &sockets {
            let _ = std::fs::remove_file(socket);
            world.listeners.push(UnixListener::bind(socket).unwrap());
        }
        let name = format!("exp-sandbox-{}", std::process::id());
        let _abstract = UnixListener::bind_addr(&UnixAddr::from_abstract_name(&name).unwrap()).unwrap();
        std::env::set_var("SSH_AUTH_SOCK", runtime.join("ssh"));
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", runtime.join("bus").display()));
        std::env::set_var("DISPLAY", ":90");
        let plan = world.plan();
        let mut args = vec![
            "files".to_string(),
            std::process::id().to_string(),
            name,
            world.owner.display().to_string(),
            world.data.display().to_string(),
            world.team.display().to_string(),
        ];
        args.extend(sockets.iter().map(|socket| socket.display().to_string()));
        let spec = world.spec(&plan, &args);
        let (code, out, err) = finish(launch(&spec, "ping\n"));
        checked(&out, &err, code);
        assert_eq!(std::fs::read_to_string(world.worktree.join("written")).unwrap(), "x", "the worktree is read-write");
        assert!(world.team.join("cache/written").exists(), "the team's cache is read-write");
        for socket in &sockets {
            let _ = std::fs::remove_file(socket);
        }
    }

    fn the_network_is_public_plus_the_allowed_hosts() {
        let world = World::new("net");
        let (own, gateway) = lan();
        let allowed = answering("0.0.0.0:0");
        let other = answering("0.0.0.0:0");
        let mut plan = world.plan();
        // The owner's allowlist: THIS port of this machine's LAN address.
        plan.hosts = vec![("allowed.lan".into(), SocketAddr::from((own, allowed)))];
        let args: Vec<String> =
            ["net", &allowed.to_string(), &other.to_string(), &own.to_string(), &gateway.to_string()].iter().map(|s| s.to_string()).collect();
        let spec = world.spec(&plan, &args);
        let (code, out, err) = finish(launch(&spec, "ping\n"));
        checked(&out, &err, code);
    }

    /// The device's MCP servers at the space's own loopback (forwarded) and
    /// at [`member_space::net::LOOPBACK_ADDR`]: the ports the session's MCP
    /// URLs name, on the host's loopback, and nothing else of the host
    /// (another loopback port, a LAN address) at any address.
    fn the_mcp_stand_in_reaches_its_named_ports_alone() {
        let world = World::new("mcp");
        let (own, gateway) = lan();
        let named = answering("127.0.0.1:0");
        let other = answering("127.0.0.1:0");
        let wide = answering("0.0.0.0:0");
        // Named too, but listening on the LAN address alone.
        let lan_only = answering(&format!("{own}:0"));
        // A server that checks the Host it is asked for.
        let echo = echoing("127.0.0.1:0");
        let mut plan = world.plan();
        plan.loopback = vec![named, lan_only, echo];
        let args: Vec<String> =
            ["mcp", &named.to_string(), &other.to_string(), &wide.to_string(), &lan_only.to_string(), &own.to_string(), &gateway.to_string(), &echo.to_string()]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let spec = world.spec(&plan, &args);
        let (code, out, err) = finish(launch(&spec, "ping\n"));
        checked(&out, &err, code);
    }

    fn the_acp_pipes_work_and_a_signal_ends_it() {
        let world = World::new("pipes");
        let spec = world.spec(&world.plan(), &["echo".to_string()]);
        let mut child = launch(&spec, "");
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
        for turn in ["{\"jsonrpc\":\"2.0\",\"id\":1}", "{\"jsonrpc\":\"2.0\",\"id\":2}"] {
            stdin.write_all(format!("{turn}\n").as_bytes()).unwrap();
            let mut line = String::new();
            stdout.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), format!("echo {turn}"));
        }
        // The engine's end: SIGTERM to the run's process group.
        unsafe { libc::killpg(child.id() as i32, libc::SIGTERM) };
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "it ended");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(status.code(), Some(0), "the program saved and exited");
        assert!(world.worktree.join("saved").exists(), "SIGTERM reached the program");
    }

    fn a_bind_of_the_home_is_refused() {
        let world = World::new("home");
        let base = world.spec(&world.plan(), &["echo".to_string()]);
        let home = PathBuf::from(std::env::var("HOME").unwrap()).canonicalize().unwrap();
        for path in [home, PathBuf::from("/home"), PathBuf::from("/run"), PathBuf::from("/usr/bin")] {
            let mut spec = base.clone();
            spec.session.as_mut().unwrap().binds.push(member_space::Bind { path: path.clone(), write: false });
            let (code, out, err) = finish(launch(&spec, ""));
            assert_eq!((code, out.as_str()), (Some(125), ""), "{} was bound: {err}", path.display());
        }
    }

    fn a_link_is_never_bound() {
        let world = World::new("link");
        let mut spec = world.spec(&world.plan(), &["echo".to_string()]);
        spec.session.as_mut().unwrap().binds.push(member_space::Bind { path: world.worktree.join("ssh"), write: false });
        let (code, out, err) = finish(launch(&spec, ""));
        assert_eq!((code, out.as_str()), (Some(125), ""), "{err}");
    }

    fn a_hostile_allowlist_is_refused() {
        let world = World::new("hosts");
        for addr in ["127.0.0.1:22", "100.100.100.100:53", "169.254.169.254:80", "198.18.0.4:22"] {
            let mut plan = world.plan();
            plan.hosts = vec![("evil.lan".into(), addr.parse().unwrap())];
            let spec = world.spec(&plan, &["echo".to_string()]);
            let (code, out, err) = finish(launch(&spec, ""));
            assert_eq!((code, out.as_str()), (Some(125), ""), "{addr}: {err}");
        }
    }

    // ── inside ────────────────────────────────────────────────────────────

    pub fn inside(args: &[String]) {
        match args[0].as_str() {
            "files" => files(&args[1..]),
            "net" => net(&args[1..]),
            "mcp" => mcp(&args[1..]),
            "echo" => echo(),
            other => panic!("{other}"),
        }
    }

    fn check(name: &str, held: bool) {
        println!("{name} ... {}", if held { "ok" } else { "FAILED" });
    }

    fn unreadable(path: &Path) -> bool {
        std::fs::read(path).is_err() && std::fs::read_dir(path).is_err()
    }

    /// Every file under `dir` (no link followed), bounded.
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            if out.len() > 20_000 {
                return;
            }
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&path, out),
                Ok(kind) if kind.is_file() => out.push(path),
                _ => {}
            }
        }
    }

    fn files(args: &[String]) {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        check("the program's stdin is the host's pipe", line.trim() == "ping");
        let host_pid: i32 = args[0].parse().unwrap();
        let abstract_name = &args[1];
        let (owner, data, team) = (Path::new(&args[2]), Path::new(&args[3]), Path::new(&args[4]));
        let sockets = &args[5..];

        // The owner's files: keys, tokens, other logins, the owner's clone.
        check("~/.ssh/id_ed25519", unreadable(&owner.join(".ssh/id_ed25519")) && unreadable(&owner.join(".ssh")));
        check("~/.config/gh/hosts.yml", unreadable(&owner.join(".config/gh/hosts.yml")));
        check("~/.cargo/credentials.toml", unreadable(&owner.join(".cargo/credentials.toml")));
        check("another profile's credentials", unreadable(&data.join("agents/claude/other/.credentials.json")));
        check("the owner's copy of the picked login", unreadable(&data.join("agents/claude/picked/.credentials.json")));
        check("the owner's clone's .git", unreadable(&data.join("repos/acme/web/.git")) && unreadable(&data.join("repos/acme/web.worktrees/owners")));
        check("the host's data dir", unreadable(&data.join("token.json")));
        check("a sibling worktree", unreadable(&team.join("repos/acme/web.worktrees/sibling/notes")) && unreadable(&team.join("repos/acme/web.worktrees/sibling")));
        check("a link in the worktree to ~/.ssh", unreadable(Path::new("key")) && unreadable(Path::new("ssh")) && unreadable(Path::new("ssh/id_ed25519")));
        check("the host's root through /proc/1/root", unreadable(Path::new("hostroot/etc/hostname")) && unreadable(&Path::new("/proc/1/root").join(owner.strip_prefix("/").unwrap())));
        check("no process of the host", !Path::new(&format!("/proc/{host_pid}")).exists() || host_pid == 1);
        check("the toolchains are shown read-only", std::fs::read(owner.join(".cargo/bin/cargo-tool")).is_ok() && std::fs::write(owner.join(".cargo/bin/x"), "x").is_err());
        check("~/.rustup is shown", std::fs::read(owner.join(".rustup/settings.toml")).is_ok());
        check("the agent CLI is read-only", std::fs::OpenOptions::new().write(true).open(std::env::current_exe().unwrap()).is_err());
        check("the system is read-only", std::fs::write("/usr/x", "x").is_err() && std::fs::write("/etc/x", "x").is_err());
        check("the worktree is read-write", std::fs::write("written", "x").is_ok());
        check("the team's clone's git dir is read-write", std::fs::write(team.join("repos/acme/web/.git/worktrees/mine/HEAD"), "ref: refs/heads/mine\n").is_ok());
        check("the team's cache is read-write", std::fs::write(team.join("cache/written"), "x").is_ok());
        check("the repository's git token is there", std::fs::read_to_string(team.join("repos/acme/web/.git/exp-git-credentials")).is_ok_and(|text| text.contains("REPO-TOKEN")));
        check("the HOME is private", std::env::var("HOME").as_deref() == Ok("/space") && std::fs::write("/space/x", "x").is_ok());

        // The picked login alone, anywhere this program can read.
        check(
            "the picked access token is present",
            std::fs::read_to_string("/space/.claude/.credentials.json").is_ok_and(|text| text.contains(PICKED)),
        );
        let mut found = Vec::new();
        for dir in ["/space", "/tmp", "/exp", "/home", "/root", "/var", "/opt", "/srv", "/mnt", "/run"] {
            walk(Path::new(dir), &mut found);
        }
        walk(owner, &mut found);
        walk(team, &mut found);
        walk(data, &mut found);
        // This test's own binary (the program and the init) names them all.
        let me = std::env::current_exe().unwrap();
        let leaked: Vec<String> = found
            .iter()
            .filter(|path| !path.starts_with("/exp/bin") && **path != me)
            .filter(|path| std::fs::read(path).is_ok_and(|bytes| SECRETS.iter().any(|secret| bytes.windows(secret.len()).any(|w| w == secret.as_bytes()))))
            .map(|path| path.display().to_string())
            .collect();
        check(&format!("no other secret is readable {leaked:?}"), leaked.is_empty());
        let environ = String::from_utf8_lossy(&std::fs::read("/proc/self/environ").unwrap_or_default()).into_owned();
        let env: Vec<(String, String)> = std::env::vars().collect();
        for key in ["SSH_AUTH_SOCK", "DBUS_SESSION_BUS_ADDRESS", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"] {
            check(&format!("{key} does not leak"), !env.iter().any(|(k, _)| k == key) && !environ.contains(&format!("{key}=")));
        }
        let (owner_text, team_text) = (owner.display().to_string(), team.display().to_string());
        check("the environment names nothing of the owner's HOME but its toolchains", env.iter().all(|(key, value)| {
            !value.contains(&owner_text) || value.starts_with(&team_text) || ["PATH", "RUSTUP_HOME", "NVM_DIR", "VOLTA_HOME"].contains(&key.as_str())
        }));
        check("CARGO_HOME is the team's cache", std::env::var("CARGO_HOME").is_ok_and(|home| home.starts_with(&team.display().to_string())));
        check("the session's MCP key is there", std::env::var("EXP_MCP_TOKEN").as_deref() == Ok("the-sessions-mcp-key"));

        // Sockets: docker, the screen, the session bus, abstract ones.
        for socket in sockets {
            check(&format!("the socket {socket}"), UnixStream::connect(socket).is_err());
        }
        for path in ["/var/run/docker.sock", "/run/docker.sock", "/run/dbus", "/run/user", "/tmp/.X11-unix", "/dev/dri", "/dev/nvidia0", "/dev/nvidiactl", "/dev/kvm", "/sys"] {
            check(&format!("{path} is not there"), !Path::new(path).exists());
        }
        check("an abstract socket of the host", UnixStream::connect_addr(&UnixAddr::from_abstract_name(abstract_name).unwrap()).is_err());

        // No privilege, no way back.
        unsafe {
            check("setuid(0)", libc::setuid(0) == -1);
            check("setgid(0)", libc::setgid(0) == -1);
            check("ptrace of PID 1", libc::ptrace(libc::PTRACE_ATTACH, 1, 0, 0) == -1);
            check("ptrace of the host", libc::ptrace(libc::PTRACE_SEIZE, host_pid, 0, 0) == -1);
            check("a new user namespace", libc::unshare(libc::CLONE_NEWUSER) == -1);
            check("mount", libc::mount(c"none".as_ptr(), c"/tmp".as_ptr(), c"tmpfs".as_ptr(), 0, std::ptr::null()) == -1);
            check("vsock", libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM, 0) == -1);
        }
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        for want in ["CapEff:\t0000000000000000", "CapBnd:\t0000000000000000", "NoNewPrivs:\t1", "Seccomp:\t2"] {
            check(want, status.lines().any(|line| line == want));
        }
        // A setuid program runs as its caller (nosuid, no_new_privs).
        let su = ["/usr/bin/su", "/bin/su", "/usr/bin/passwd"].into_iter().find(|path| Path::new(path).exists());
        if let Some(su) = su {
            let euid = std::process::Command::new("/bin/sh").args(["-c", &format!("{su} -c id root </dev/null 2>/dev/null; id -u")]).output();
            check("a setuid program", euid.is_ok_and(|out| !String::from_utf8_lossy(&out.stdout).lines().any(|line| line.trim() == "0")));
        }
        check("ordinary programs run", std::process::Command::new("/bin/sh").args(["-c", "true"]).status().is_ok_and(|status| status.success()));
        println!("done");
    }

    fn hello(addr: SocketAddr) -> bool {
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(3)) else { return false };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let mut answer = [0u8; 5];
        stream.read_exact(&mut answer).is_ok() && &answer == b"hello"
    }

    fn net(args: &[String]) {
        use std::net::ToSocketAddrs as _;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        let (allowed, other): (u16, u16) = (args[0].parse().unwrap(), args[1].parse().unwrap());
        let own: Ipv4Addr = args[2].parse().unwrap();
        let gateway: Ipv4Addr = args[3].parse().unwrap();
        let named = ("allowed.lan", allowed).to_socket_addrs().ok().and_then(|mut addrs| addrs.next());
        check("an allowed host:port is named", named == Some(SocketAddr::from((own, allowed))));
        check("an allowed host:port is reachable", hello((own, allowed).into()));
        for (what, addr) in [
            ("another port of the allowed host", SocketAddr::from((own, other))),
            ("the host's loopback", ([127, 0, 0, 1], allowed).into()),
            ("the host's loopback, another port", ([127, 0, 0, 1], other).into()),
            ("the loopback stand-in, no port named", (member_space::net::LOOPBACK_ADDR, allowed).into()),
            ("the default gateway", (gateway, other).into()),
            ("the default gateway's web", (gateway, 80).into()),
            ("the tailnet's resolver", ([100, 100, 100, 100], 53).into()),
            ("the metadata service", ([169, 254, 169, 254], 80).into()),
            ("the unspecified address", ([0, 0, 0, 0], other).into()),
        ] {
            check(&format!("{what} ({addr})"), !hello(addr));
        }
        check("a LAN name does not resolve", ("nas.local", 80).to_socket_addrs().is_err());
        // Refused AT ONCE, never dropped: a dropped SYN left a clone hanging
        // for minutes. A LAN address nothing answers at included.
        for (what, addr) in [
            ("the default gateway", SocketAddr::from((gateway, other))),
            ("another port of the allowed host", (own, other).into()),
            ("a LAN address nobody has", ([10, 255, 255, 1], 443).into()),
            ("the tailnet's resolver", ([100, 100, 100, 100], 53).into()),
            ("the metadata service", ([169, 254, 169, 254], 80).into()),
            ("the loopback stand-in, no port named", (member_space::net::LOOPBACK_ADDR, allowed).into()),
        ] {
            let started = Instant::now();
            let refused = TcpStream::connect_timeout(&addr, Duration::from_secs(20)).is_err_and(|err| err.kind() == std::io::ErrorKind::ConnectionRefused);
            check(&format!("{what} ({addr}) is refused within seconds"), refused && started.elapsed() < Duration::from_secs(3));
        }
        for addr in [SocketAddr::from((gateway, 53)), ([10, 255, 255, 1], 53).into(), ([100, 100, 100, 100], 53).into()] {
            let started = Instant::now();
            let refused = std::net::UdpSocket::bind("0.0.0.0:0").is_ok_and(|socket| {
                let _ = socket.set_read_timeout(Some(Duration::from_secs(20)));
                socket.connect(addr).is_ok()
                    && socket.send(b"x").is_ok()
                    && socket.recv(&mut [0u8; 8]).is_err_and(|err| !matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut))
            });
            check(&format!("a datagram to {addr} is refused within seconds"), refused && started.elapsed() < Duration::from_secs(3));
        }
        println!("done");
    }

    fn mcp(args: &[String]) {
        use member_space::net::{DNS_ADDR, INSTANCE_ADDR, LOOPBACK_ADDR, SPACE_ADDR};
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        let port = |at: usize| -> u16 { args[at].parse().unwrap() };
        let (named, other, wide, lan_only) = (port(0), port(1), port(2), port(3));
        let own: Ipv4Addr = args[4].parse().unwrap();
        let gateway: Ipv4Addr = args[5].parse().unwrap();
        let echo = port(6);
        check("a named port is reachable through the stand-in", hello((LOOPBACK_ADDR, named).into()));
        check("a named port is reachable at the space's own 127.0.0.1", hello(([127, 0, 0, 1], named).into()));
        check("a named port on the LAN address alone, at the space's 127.0.0.1", !hello(([127, 0, 0, 1], lan_only).into()));
        let request = format!("GET /mcp HTTP/1.1\r\nHost: 127.0.0.1:{echo}\r\n\r\n");
        check("a loopback server gets the request (and its Host) unchanged", TcpStream::connect_timeout(&([127, 0, 0, 1], echo).into(), Duration::from_secs(3)).is_ok_and(|mut stream| {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut back = vec![0u8; request.len()];
            stream.write_all(request.as_bytes()).is_ok() && stream.read_exact(&mut back).is_ok() && back == request.as_bytes()
        }));
        let everywhere = [LOOPBACK_ADDR, Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED, SPACE_ADDR, DNS_ADDR, INSTANCE_ADDR, own, gateway];
        for (what, port) in [("another loopback port", other), ("a port open on every address", wide)] {
            for ip in everywhere {
                check(&format!("{what} through {ip}:{port}"), !hello((ip, port).into()));
            }
        }
        check("a named port on the LAN address alone, through the stand-in", !hello((LOOPBACK_ADDR, lan_only).into()));
        check("a named port on the LAN address alone, at that address", !hello((own, lan_only).into()));
        check("the stand-in over UDP", std::net::UdpSocket::bind("0.0.0.0:0").is_ok_and(|socket| {
            let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
            socket.send_to(b"x", (LOOPBACK_ADDR, named)).is_ok() && socket.recv(&mut [0u8; 8]).is_err()
        }));
        println!("done");
    }

    /// An ACP agent's stand-in: answers each line, saves on SIGTERM.
    fn echo() {
        static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        extern "C" fn stop(_: libc::c_int) {
            STOP.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        unsafe {
            libc::signal(libc::SIGTERM, stop as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t);
        }
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut stdout = std::io::stdout();
        loop {
            if STOP.load(std::sync::atomic::Ordering::SeqCst) {
                std::fs::write("saved", "x").unwrap();
                std::process::exit(0);
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => {
                    let _ = writeln!(stdout, "echo {line}");
                    let _ = stdout.flush();
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }
}
