//! `install.sh` against a made-up release: the binary it installs is the
//! person's own, so the note that the ARC app brought one goes (#ARC-113).
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

const NOTE: &str = ".exponential-from-arc";

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn an_install_by_hand_takes_over_the_arc_apps_binary() {
    let root = std::env::temp_dir().join(format!("exp-install-sh-{}", std::process::id()));
    let (tools, home) = (root.join("tools"), root.join("home"));
    let bin = home.join(".local/bin");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    script(&bin.join("exponential"), "#!/bin/sh\n# ARC's\n");
    std::fs::write(bin.join(NOTE), "{\"app\":\"/Applications/ARC.app/Contents/MacOS\"}\n").unwrap();
    // The release: a program that says yes to everything, and no checksum
    // tool finds a wrong sum.
    script(&tools.join("uname"), "#!/bin/sh\n[ \"$1\" = -s ] && echo Linux || echo x86_64\n");
    script(&tools.join("sha256sum"), "#!/bin/sh\ncat >/dev/null\n");
    script(
        &tools.join("curl"),
        "#!/bin/sh\nout=\nwhile [ $# -gt 0 ]; do [ \"$1\" = -o ] && { out=$2; shift; }; url=$1; shift; done\ncase \"$url\" in\n  *api.github.com*) echo '\"tag_name\": \"cli-v9.9.9\"' ;;\n  *SHA256SUMS.txt) echo 'sum exponential-x86_64-unknown-linux-gnu' > \"$out\" ;;\n  *) printf '#!/bin/sh\\n# by hand\\n' > \"$out\" ;;\nesac\n",
    );
    let path = format!("{}:/usr/bin:/bin", tools.display());
    // As a service would run it: no key of this shell's reaches it.
    let done = Command::new("sh")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../site/public/install.sh"))
        .env_clear()
        .envs([("PATH", path.as_str()), ("HOME", home.to_str().unwrap()), ("EXP_NO_DAEMON", "1"), ("EXP_TOKEN", "made-up")])
        .stdin(Stdio::null())
        .output()
        .unwrap();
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
