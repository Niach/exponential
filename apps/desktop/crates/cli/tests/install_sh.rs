//! `install.sh` against a made-up release: the binary it installs is the
//! person's own, so the note that the ARC app brought one goes (#ARC-113).
//! Which release: our own server's, GitHub's list only without it.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

const NOTE: &str = ".exponential-from-arc";

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A network where our server and GitHub's interface answer with these commands.
fn curl(tools: &Path, urls: &Path, ours: &str, github: &str) {
    script(
        &tools.join("curl"),
        &format!(
            "#!/bin/sh\nout=/dev/stdout\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in -o) out=$2; shift ;; http*) url=$1 ;; esac\n  shift\ndone\necho \"$url\" >> '{}'\ncase \"$url\" in\n  *app.exponential.at/api/version) {ours} ;;\n  *api.github.com*) {github} ;;\n  *SHA256SUMS.txt) echo 'sum  exponential-x86_64-unknown-linux-gnu' > \"$out\" ;;\n  *) printf '#!/bin/sh\\n# by hand\\n' > \"$out\" ;;\nesac\n",
            urls.display()
        ),
    );
}

fn install(tools: &Path, home: &Path) -> std::process::Output {
    let path = format!("{}:/usr/bin:/bin", tools.display());
    // As a service would run it: no key of this shell's reaches it.
    Command::new("sh")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../site/public/install.sh"))
        .env_clear()
        .envs([("PATH", path.as_str()), ("HOME", home.to_str().unwrap()), ("EXP_NO_DAEMON", "1"), ("EXP_TOKEN", "made-up")])
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// A program that says yes to everything, and no checksum tool finds a wrong sum.
fn tools(root: &Path) -> std::path::PathBuf {
    let tools = root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    script(&tools.join("uname"), "#!/bin/sh\n[ \"$1\" = -s ] && echo Linux || echo x86_64\n");
    script(&tools.join("sha256sum"), "#!/bin/sh\ncat >/dev/null\n");
    tools
}

const OFFERED: &str = r#"echo '{"desktop":{"min":"0.14.1","latest":"1.1.1"},"cli":{"min":"0.14.1","latest":"9.9.9"}}'"#;
const LISTED: &str = r#"printf '"tag_name": "desktop-v8.8.9"\n"tag_name": "cli-v8.8.8"\n'"#;

#[test]
fn github_is_asked_for_the_newest_release_only_without_our_server() {
    let root = std::env::temp_dir().join(format!("exp-install-which-{}", std::process::id()));
    let tools = tools(&root);
    for (name, server, github, version) in [
        ("github-limit", OFFERED, "exit 22", Some("9.9.9")),
        ("both", OFFERED, LISTED, Some("9.9.9")),
        ("no-server", "exit 6", LISTED, Some("8.8.8")),
        ("nothing-offered", r#"echo '{"desktop":{"latest":"1.1.1"},"cli":{"min":null,"latest":null}}'"#, LISTED, Some("8.8.8")),
        // Never anything but one of our releases, whatever our server says.
        ("empty", "exit 0", LISTED, Some("8.8.8")),
        ("a-page", "echo '<html>sign in</html>'", LISTED, Some("8.8.8")),
        ("another-address", r#"echo '{"cli":{"latest":"https://example.com/x"}}'"#, LISTED, Some("8.8.8")),
        ("a-path", r#"echo '{"cli":{"latest":"9/../../evil"}}'"#, LISTED, Some("8.8.8")),
        ("a-command", r#"echo '{"cli":{"latest":"9.9.9$(touch hacked)"}}'"#, LISTED, Some("8.8.8")),
        ("neither", "exit 6", "exit 22", None),
    ] {
        let (home, urls) = (root.join(name), root.join(format!("{name}.urls")));
        std::fs::create_dir_all(&home).unwrap();
        curl(&tools, &urls, server, github);
        let done = install(&tools, &home);
        assert_eq!(done.status.success(), version.is_some(), "{name}: {}", String::from_utf8_lossy(&done.stderr));
        if version.is_none() {
            assert!(String::from_utf8_lossy(&done.stderr).contains("asked app.exponential.at and api.github.com"), "{name}");
            assert!(!home.join(".local/bin/exponential").exists(), "{name}");
        }
        let asked = std::fs::read_to_string(&urls).unwrap();
        let ours = ["https://app.exponential.at/api/version", "https://api.github.com/repos/Niach/exponential/", "https://github.com/Niach/exponential/releases/download/cli-v"];
        assert!(asked.lines().all(|url| ours.iter().any(|ok| url.starts_with(ok))), "{name}: {asked}");
        assert_eq!(asked.contains("api.github.com"), version != Some("9.9.9"), "{name}: {asked}");
        if let Some(version) = version {
            assert!(asked.contains(&format!("/cli-v{version}/exponential-x86_64-unknown-linux-gnu")), "{name}: {asked}");
        }
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_install_by_hand_takes_over_the_arc_apps_binary() {
    let root = std::env::temp_dir().join(format!("exp-install-sh-{}", std::process::id()));
    let (tools, home) = (tools(&root), root.join("home"));
    let bin = home.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    script(&bin.join("exponential"), "#!/bin/sh\n# ARC's\n");
    std::fs::write(bin.join(NOTE), "{\"app\":\"/Applications/ARC.app/Contents/MacOS\"}\n").unwrap();
    curl(&tools, &root.join("urls"), OFFERED, LISTED);
    let done = install(&tools, &home);
    assert!(done.status.success(), "{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr));
    assert!(std::fs::read_to_string(bin.join("exponential")).unwrap().contains("by hand"));
    assert!(!bin.join(NOTE).exists(), "the note stayed");
    // The three that know the note mean the same file.
    for file in ["../arc-tray/src/runner.rs", "src/commands/uninstall.rs"] {
        let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
        assert!(text.contains(&format!("\"{NOTE}\"")), "{file} names another note");
    }
    std::fs::remove_dir_all(&root).unwrap();
}
